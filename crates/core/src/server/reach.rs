//! The other addresses of this machine: open while the owner wants its network to reach it, a group or a contact its
//! tailnet, or a contact its network, and told when they change.
//!
//! Each address has a listener of its own beside the one of the loopback, on the same port. So nothing restarts when
//! the setting or the network changes, and whoever came through a door that closes is sent away.

use super::{Server, Start};
use crate::{contacts, error::log, group, policy, settings::settings};
use anyhow::{Context, Result};
use api::{Time, devices::NetworkChanged, policy::Rule};
use futures_util::{FutureExt, StreamExt};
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
    task::JoinHandle,
    time::sleep,
};

/// How long to wait after something the system refused.
const BREATH: Duration = Duration::from_secs(1);

/// Opens the door of the core. The first of the usual ports that is free will do, but one that was asked for is where a
/// proxy looks.
pub async fn listen(start: &Start<'_>, last: Option<u16>) -> Result<TcpListener> {
    let mut address = IpAddr::from(Ipv4Addr::LOCALHOST);
    if let Some(host) = &start.host {
        let found = lookup_host((host.as_str(), 0)).await.with_context(|| format!("there is no address {host}"))?;
        let found = found.map(|found| found.ip()).next().unwrap_or(address);
        if found.is_loopback() || !policy::forbids(Rule::NetworkLan) {
            address = found;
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

/// What a door lets in.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Door {
    Everybody,
    /// Contacts of the local network, and what they ask.
    Contacts,
}

/// Where contacts of the local network come in.
#[derive(Default)]
pub struct Near {
    pub open: Vec<Ipv4Addr>,
    /// The firewall of the system is in the way.
    pub is_shut: bool,
    /// This core was told where to listen, and opens nothing else.
    pub is_told: bool,
}

#[derive(Default)]
pub struct Reach {
    /// Rung when the settings change.
    pub asked: Notify,
    pub contacts: watch::Sender<Near>,
    /// The addresses that are open now, the likeliest to be the home's network first.
    open: Mutex<Vec<Ipv4Addr>>,
    /// Every address of this machine but the loopback, open or not.
    pub own: Mutex<Vec<IpAddr>>,
}

impl Reach {
    pub fn address(&self) -> Option<Ipv4Addr> {
        self.open.lock().first().copied()
    }

    /// Where a phone finds the core that this machine finds at `here`.
    pub fn url(&self, here: &str) -> String {
        self.address().map_or_else(|| here.into(), |address| here.replace("127.0.0.1", &address.to_string()))
    }

    /// Everywhere another machine finds that core.
    pub fn all(&self, here: &str) -> Vec<String> {
        self.open.lock().iter().map(|address| here.replace("127.0.0.1", &address.to_string())).collect()
    }

    pub fn has(&self, name: &str) -> bool {
        self.open.lock().iter().any(|address| address.to_string() == name)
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
    pub fn open(server: &'static Server, listener: TcpListener, door: Door) -> Self {
        let (open, mut closed) = watch::channel(());
        let mut ending = server.app.ending.subscribe();
        let ended = tokio::spawn(async move {
            loop {
                tokio::select! {
                    accepted = listener.accept() => match accepted {
                        Ok((stream, from)) => drop(tokio::spawn(server.connect(stream, from.ip(), closed.clone(), door))),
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
    let mut doors: BTreeMap<Ipv4Addr, (Door, Listening)> = BTreeMap::new();
    app.reach.contacts.send_modify(|near| near.is_told = is_told);
    let mut told = None;
    let only = server.info.endpoint.host.parse::<IpAddr>().ok().filter(|_| is_told);
    loop {
        // Several addresses change together.
        while network.next().now_or_never().flatten().is_some_and(|change| change.is_ok()) {}
        let addresses: BTreeSet<IpAddr> =
            network.iter().map(|net| net.addr()).filter(|address| !address.is_loopback()).collect();
        let is_home = app.read(|view| settings(view)).is_ok_and(|settings| settings.listen_on_lan);
        let is_group = group::is_in(app) && !policy::forbids(Rule::NetworkGroups);
        let is_awaited = || app.read(|view| contacts::is_awaited(view, Time::now())).unwrap_or_default();
        let is_tailnet_open = env::var_os("BOITE_TAILNET").is_none_or(|open| open != "0") && (is_group || is_awaited());
        let is_wanted = |address: &Ipv4Addr| match only {
            Some(only) => only == *address || only.is_unspecified() && !address.is_link_local(),
            None => is_home && !address.is_link_local() || is_tailnet_open && is_tailnet(*address),
        };
        let all = addresses
            .iter()
            .filter_map(|address| if let IpAddr::V4(address) = address { Some(*address) } else { None });
        let mut wanted: BTreeMap<Ipv4Addr, Door> =
            all.filter(is_wanted).map(|address| (address, Door::Everybody)).collect();
        let is_near =
            only.is_none() && app.read(|view| contacts::is_awaited_near(app, view, Time::now())).unwrap_or_default();
        let near = if is_near { contacts::doors().await } else { Some(vec![]) };
        for address in near.iter().flatten() {
            wanted.entry(*address).or_insert(Door::Contacts);
        }
        let is_gone = |address: &Ipv4Addr, door: Door| wanted.get(address) != Some(&door);
        let closed: Vec<_> = doors.extract_if(.., |address, (door, _)| is_gone(address, *door)).collect();
        for (_, (_, door)) in closed {
            door.close().await;
        }
        for (address, door) in &wanted {
            if only.is_none()
                && let Entry::Vacant(place) = doors.entry(*address)
            {
                match TcpListener::bind((*address, server.info.endpoint.port)).await {
                    Ok(listener) => drop(place.insert((*door, Listening::open(server, listener, *door)))),
                    Err(error) => log!("network: could not listen on {address}: {error}"),
                }
            }
        }
        app.reach.contacts.send_modify(|now| {
            now.is_shut = near.is_none();
            now.open = near.unwrap_or_default();
            now.open.retain(|address| doors.contains_key(address));
        });
        let is_open = |address: &Ipv4Addr| only.is_some() || doors.contains_key(address);
        let mut open: Vec<Ipv4Addr> = wanted
            .into_iter()
            .filter(|(address, door)| *door == Door::Everybody && is_open(address))
            .map(|(address, _)| address)
            .collect();
        open.sort_by_key(rank);
        let now = Some((addresses, open));
        if now != told {
            let (addresses, open) = now.as_ref().expect("it was just read");
            app.reach.open.lock().clone_from(open);
            *app.reach.own.lock() = addresses.iter().copied().collect();
            let addresses = addresses.iter().map(ToString::to_string).collect();
            app.hub.lock().emit(&NetworkChanged { addresses });
            if told.is_some() {
                contacts::moved(app);
            }
            told = now;
        }
        group::moved(app);
        tokio::select! {
            Some(change) = network.next() => if let Err(error) = change {
                log!("network: {error}");
                sleep(BREATH).await;
            },
            () = app.reach.asked.notified() => {}
        }
    }
}

/// Whether only the machines of the owner's tailnet reach it. Those of a group find each other there, wherever they are.
pub fn is_tailnet(address: Ipv4Addr) -> bool {
    matches!(address.octets(), [100, 64..=127, ..])
}

/// A box at home gives addresses in 192.168, and containers and virtual machines make theirs in 172.16.
pub fn rank(address: &Ipv4Addr) -> u8 {
    match address.octets() {
        [192, 168, ..] => 0,
        [10, ..] => 1,
        [172, 16..=31, ..] => 3,
        _ => 2,
    }
}
