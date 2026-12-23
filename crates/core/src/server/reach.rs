//! The other addresses of this machine: open while the owner wants its network to reach it, or a group does, and told
//! when they change. A group needs the tailnet and the network of the home, and nothing else.
//!
//! Each address has a listener of its own beside the one of the loopback, on the same port. So nothing restarts when
//! the setting or the network changes, and whoever came through a door that closes is sent away.

use super::{Server, Start, magic_dns};
use crate::{
    App,
    devices::firewall::{self, Gate},
    error::log,
    group, policy,
    settings::settings,
};
use anyhow::{Context, Result};
use api::{devices::NetworkChanged, policy::Rule};
use futures_util::{FutureExt, StreamExt};
use host::network::{Address, Leads};
use if_watch::tokio::IfWatcher;
use parking_lot::Mutex;
use std::{
    collections::{BTreeMap, BTreeSet, btree_map::Entry},
    env,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    time::Duration,
};
use tokio::{
    net::{TcpListener, lookup_host},
    sync::{Notify, watch},
    task::{JoinHandle, JoinSet},
    time::sleep,
};

/// How long to wait after something the system refused.
const BREATH: Duration = Duration::from_secs(1);
/// How long what the firewall and the tailnet said is good for.
const AGAIN: Duration = Duration::from_mins(2);

/// Opens the door of the core. The first of the usual ports that is free will do, but one that was asked for is where a
/// proxy looks.
pub async fn listen(start: &Start<'_>, last: Option<u16>) -> Result<TcpListener> {
    let mut address = IpAddr::from(Ipv4Addr::LOCALHOST);
    if let Some(host) = &start.host {
        let found = lookup_host((host.as_str(), 0)).await.with_context(|| format!("there is no address {host}"))?;
        let found = found.map(|found| found.ip()).next().unwrap_or(address);
        match policy::check(Rule::NetworkLan) {
            Err(why) if !found.is_loopback() => {
                log!("listening on {address}, not {host}: {}", why.problem().message);
            }
            _ => address = found,
        }
    }
    if let Some(port) = start.port {
        return TcpListener::bind((address, port)).await.with_context(|| format!("could not listen on port {port}"));
    }
    let usual = if start.channel == "dev" { 7347..=7356 } else { 7337..=7346 };
    for port in last.into_iter().chain(usual) {
        if let Ok(listener) = TcpListener::bind((address, port)).await {
            return Ok(listener);
        }
    }
    Ok(TcpListener::bind((address, 0)).await?)
}

/// Where this machine finds a core that listens at `address`.
pub fn here(address: SocketAddr) -> SocketAddr {
    match address.ip() {
        ip if ip.is_unspecified() => (Ipv4Addr::LOCALHOST, address.port()).into(),
        _ => address,
    }
}

#[derive(Default)]
pub struct Reach {
    /// Rung when the settings change, or what the firewall says.
    pub asked: Notify,
    pub gate: Gate,
    /// The addresses that are open now, the one to give to a phone first.
    open: Mutex<Vec<(Ipv4Addr, Leads)>>,
    /// What the tailnet calls this machine at an address.
    name: Mutex<Option<(Ipv4Addr, String)>>,
}

impl Reach {
    pub fn address(&self) -> Option<Ipv4Addr> {
        self.open.lock().first().map(|(address, _)| *address)
    }

    /// Where a phone finds the core that this machine finds at `here`.
    pub fn url(&self, here: &str) -> String {
        self.address().map_or_else(|| here.into(), |address| here.replace("127.0.0.1", &address.to_string()))
    }

    /// Everywhere another machine finds that core, what works from the most places first. A name is for machines only:
    /// they know one another by their keys, and a phone would send its own to whoever its network says has the name.
    pub fn all(&self, here: &str) -> Vec<String> {
        let mut open = self.open.lock().clone();
        open.sort_by_key(|(_, leads)| *leads);
        // An address of a guest of this machine is one only if there is no other.
        if open.first().is_some_and(|(_, leads)| *leads != Leads::Elsewhere) {
            open.retain(|(_, leads)| *leads != Leads::Elsewhere);
        }
        let name = self.name.lock().clone().filter(|(at, _)| open.iter().any(|(address, _)| address == at));
        let addresses = open.iter().map(|(address, _)| address.to_string());
        name.map(|(_, name)| name).into_iter().chain(addresses).map(|at| here.replace("127.0.0.1", &at)).collect()
    }

    pub fn has(&self, name: &str) -> bool {
        self.open.lock().iter().any(|(address, _)| address.to_string() == name)
    }

    pub fn is_open(&self) -> bool {
        !self.open.lock().is_empty()
    }
}

/// Listens for as long as it is kept.
pub struct Listening {
    open: watch::Sender<()>,
    ended: JoinHandle<()>,
}

impl Listening {
    pub fn open(server: &'static Server, listener: TcpListener) -> Self {
        let (open, mut closed) = watch::channel(());
        let mut ending = server.app.ending.subscribe();
        let ended = tokio::spawn(async move {
            loop {
                tokio::select! {
                    accepted = listener.accept() => match accepted {
                        Ok((stream, from)) => drop(tokio::spawn(server.connect(stream, from.ip(), closed.clone()))),
                        // Too many files are open, most likely: that passes.
                        Err(_) => sleep(BREATH).await,
                    },
                    _ = closed.changed() => return,
                    _ = ending.changed() => return,
                }
            }
        });
        Self { open, ended }
    }

    /// Nobody can come in once it returns.
    async fn close(self) {
        drop(self.open);
        let _ = self.ended.await;
    }
}

/// Follows the setting and the addresses for as long as the core runs. Of a core that was `told` where to listen no
/// other door opens.
pub async fn follow(server: &'static Server, is_told: bool) {
    let app = server.app;
    let mut network = match IfWatcher::new() {
        Ok(network) => network,
        Err(error) => return log!("network: its addresses cannot be read: {error}"),
    };
    let mut doors = Doors { server, open: BTreeMap::new(), refused: BTreeSet::new() };
    let mut told = None;
    let only = server.info.endpoint.host.parse::<IpAddr>().ok().filter(|_| is_told);
    let mut asked = JoinSet::new();
    loop {
        // Several addresses change together.
        while network.next().now_or_never().flatten().is_some_and(|change| change.is_ok()) {}
        let addresses: BTreeSet<IpAddr> =
            network.iter().map(|net| net.addr()).filter(|address| !address.is_loopback()).collect();
        let is_group = group::is_in(app) && !policy::forbids(Rule::NetworkGroups);
        let mut open = wanted(app, only, is_group);
        if only.is_none() {
            doors.set(&open).await;
            open.retain(|(address, _)| doors.open.contains_key(address));
        }
        open.sort_by_key(|(address, leads)| (is_group && *leads != Leads::Tailnet, rank(*address)));
        let now = Some((addresses, open));
        if now != told {
            let (addresses, open) = now.as_ref().expect("it was just read");
            app.reach.open.lock().clone_from(open);
            let addresses = addresses.iter().map(ToString::to_string).collect();
            app.hub.lock().emit(&NetworkChanged { addresses });
            told = now;
            if is_group && asked.is_empty() {
                asked.spawn(ask(app));
            }
        }
        group::moved(app);
        tokio::select! {
            Some(change) = network.next() => {
                app.reach.gate.close();
                asked = JoinSet::new();
                told = None;
                if let Err(error) = change {
                    log!("network: {error}");
                    sleep(BREATH).await;
                }
            }
            () = app.reach.asked.notified() => {}
            Some(_) = asked.join_next() => {}
            // Neither tells when a network turns public, or the machine gets another name.
            () = sleep(AGAIN), if is_group && asked.is_empty() => drop(asked.spawn(ask(app))),
        }
    }
}

/// What the doors of a group depend on, and only the system knows.
async fn ask(app: &'static App) {
    let tailnet = app.reach.open.lock().iter().find(|(_, leads)| *leads == Leads::Tailnet).map(|(address, _)| *address);
    let name = async {
        let address = tailnet?;
        Some((address, magic_dns::name(address, magic_dns::RESOLVER).await?))
    };
    let (name, _) = tokio::join!(name, firewall::status(app));
    if name.is_some() {
        *app.reach.name.lock() = name;
    }
}

/// The addresses that are to be open now: every one for the owner's network, those of the tailnet and of the home for a
/// group.
fn wanted(app: &'static App, only: Option<IpAddr>, is_group: bool) -> Vec<(Ipv4Addr, Leads)> {
    let is_home = app.read(|view| settings(view)).is_ok_and(|settings| settings.listen_on_lan);
    let is_tailnet = is_group && env::var_os("BOITE_TAILNET").is_none_or(|open| open != "0");
    let is_lan = is_group && !policy::forbids(Rule::NetworkLan);
    let is_wanted = |at: &Address| match (only, at.leads) {
        (Some(only), _) => only == at.ip || only.is_unspecified() && !at.ip.is_link_local(),
        _ if is_home => !at.ip.is_link_local(),
        (_, Leads::Tailnet) => is_tailnet,
        (_, Leads::Home) => is_lan && (!host::Firewall::IS_THERE || app.reach.gate.lets(&at.adapter)),
        (_, Leads::Elsewhere) => false,
    };
    let all = host::network::addresses().unwrap_or_else(|error| {
        log!("network: its adapters cannot be read: {error}");
        vec![]
    });
    all.into_iter().filter(is_wanted).map(|at| (at.ip, at.leads)).collect()
}

/// The addresses that have a listener of their own.
struct Doors {
    server: &'static Server,
    open: BTreeMap<Ipv4Addr, Listening>,
    /// Those that the system did not give, which is said once.
    refused: BTreeSet<Ipv4Addr>,
}

impl Doors {
    async fn set(&mut self, wanted: &[(Ipv4Addr, Leads)]) {
        let is_wanted = |address: &Ipv4Addr| wanted.iter().any(|(wanted, _)| wanted == address);
        let closed: Vec<_> = self.open.extract_if(.., |address, _| !is_wanted(address)).collect();
        for (_, door) in closed {
            door.close().await;
        }
        self.refused.retain(is_wanted);
        for (address, _) in wanted {
            let Entry::Vacant(door) = self.open.entry(*address) else { continue };
            match TcpListener::bind((*address, self.server.info.endpoint.port)).await {
                Ok(listener) => {
                    door.insert(Listening::open(self.server, listener));
                    self.refused.remove(address);
                }
                Err(error) if self.refused.insert(*address) => {
                    log!("network: could not listen on {address}: {error}");
                }
                Err(_) => {}
            }
        }
    }
}

/// A box at home gives addresses in 192.168, and containers and virtual machines make theirs in 172.16.
fn rank(address: Ipv4Addr) -> u8 {
    match address.octets() {
        [192, 168, ..] => 0,
        [10, ..] => 1,
        [172, 16..=31, ..] => 3,
        _ => 2,
    }
}
