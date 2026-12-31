//! The other addresses of this machine: open while the owner wants its network to reach it, or a group or a contact
//! does, and told when they change. A group needs the tailnet and the network of the home, and nothing else.
//!
//! Each address has a listener of its own beside the one of the loopback, on the same port. So nothing restarts when
//! the setting or the network changes, and whoever came through a door that closes is sent away.

use super::{Server, Start, magic_dns};
use crate::{
    App, contacts,
    devices::firewall::{self, Gate},
    error::log,
    group, order, policy,
    settings::settings,
};
use anyhow::{Context, Result};
use api::{Time, devices::NetworkChanged, policy::Rule};
use futures_util::FutureExt;
use host::network::{Address, Leads, Own};
use host::task::Task;
use parking_lot::Mutex;
use std::{
    collections::{BTreeMap, BTreeSet, btree_map::Entry},
    env, mem,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    time::Duration,
};
use tokio::{
    net::{TcpListener, lookup_host},
    sync::{Notify, watch},
    task::JoinSet,
    time::{sleep, timeout},
};

/// How long to wait after something the system refused.
const BREATH: Duration = Duration::from_secs(1);
/// How long whoever needs the doors of a group waits for them: a firewall is asked first, by a slow program.
const SLOW: Duration = Duration::from_secs(10);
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
    /// Rung when the settings change, or what the firewall says.
    pub asked: Notify,
    pub gate: Gate,
    pub contacts: watch::Sender<Near>,
    /// Whether the doors are as a group needs them.
    grouped: watch::Sender<bool>,
    /// The addresses that are open now, the one to give to a phone first.
    open: Mutex<Vec<(Ipv4Addr, Leads)>>,
    /// What the tailnet calls this machine at an address.
    name: Mutex<Option<(Ipv4Addr, String)>>,
    /// Every address of this machine but the loopback, open or not.
    pub own: Mutex<Vec<IpAddr>>,
}

impl Reach {
    /// Waits until the doors of a group are open. A network that is slow to say what it has keeps nobody.
    pub async fn opened(&self) {
        self.asked.notify_one();
        let mut grouped = self.grouped.subscribe();
        let _ = timeout(SLOW, grouped.wait_for(|is_grouped| *is_grouped)).await;
    }

    pub fn is_grouped(&self) -> bool {
        *self.grouped.borrow()
    }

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
        order::by_key(&mut open, |(_, leads)| *leads);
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
    ended: Task<()>,
}

impl Listening {
    pub fn open(server: &'static Server, listener: TcpListener, door: Door) -> Self {
        let (open, mut closed) = watch::channel(());
        let mut ending = server.app.ending.subscribe();
        let ended = host::task::spawn(async move {
            loop {
                tokio::select! {
                    accepted = listener.accept() => match accepted {
                        Ok((stream, from)) => drop(host::task::spawn(server.connect(stream, from.ip(), closed.clone(), door))),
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
    let mut network = match Own::open() {
        Ok(network) => network,
        Err(error) => {
            app.reach.grouped.send_replace(true);
            return log!("network: its addresses cannot be read: {error}");
        }
    };
    let mut doors = Doors { server, open: BTreeMap::new(), refused: BTreeSet::new() };
    app.reach.contacts.send_modify(|near| near.is_told = is_told);
    let (mut told, mut is_first, mut is_grouped) = (None, true, false);
    let only = server.info.endpoint.host.parse::<IpAddr>().ok().filter(|_| is_told);
    let mut asked = JoinSet::new();
    loop {
        // Several addresses change together.
        while let Some(Ok(stayed)) = network.changed().now_or_never() {
            app.reach.gate.close(&stayed);
            (asked, told) = (JoinSet::new(), None);
        }
        let addresses: BTreeSet<IpAddr> = network.now().collect();
        is_grouped = is_concerned(app, is_grouped);
        if !is_grouped {
            // These doors are about to close. Whoever takes the machine into a group waits for others from here on, and
            // whoever began before this line is seen by the second look.
            app.reach.grouped.send_replace(false);
            is_grouped = is_concerned(app, false);
        }
        let is_group = is_grouped && !policy::forbids(Rule::NetworkGroups);
        // What the firewall says decides on the doors: until then the others keep the addresses they know. An answer
        // that comes while the doors are set is for the next turn.
        let is_asked = !is_group || only.is_some() || app.reach.gate.is_asked();
        if !is_asked {
            app.reach.grouped.send_replace(false);
        }
        let mut open = wanted(app, only, is_group);
        if only.is_none() {
            let near = near(app).await;
            doors.set(&open, near.as_deref().unwrap_or_default()).await;
            open.retain(|(address, _)| doors.open.contains_key(address));
            app.reach.contacts.send_modify(|now| {
                now.is_shut = near.is_none();
                now.open = near.unwrap_or_default();
                now.open.retain(|address| doors.open.contains_key(address));
            });
        }
        order::by_key(&mut open, |(address, leads)| (is_group && *leads != Leads::Tailnet, rank(address)));
        let now = Some((addresses, open));
        let mut is_news = false;
        if now != told {
            let (addresses, open) = now.as_ref().expect("it was just read");
            app.reach.open.lock().clone_from(open);
            *app.reach.own.lock() = addresses.iter().copied().collect();
            let addresses = addresses.iter().map(ToString::to_string).collect();
            app.hub.lock().emit(&NetworkChanged { addresses });
            if !mem::take(&mut is_first) {
                contacts::moved(app);
            }
            told = now;
            is_news = true;
        }
        if is_group && (is_news || !is_asked) && asked.is_empty() {
            asked.spawn(ask(app));
        }
        app.reach.grouped.send_replace(is_grouped && is_asked);
        group::moved(app);
        tokio::select! {
            change = network.changed() => {
                app.reach.gate.close(change.as_ref().unwrap_or(&BTreeSet::new()));
                (asked, told) = (JoinSet::new(), None);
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

/// Whether a group needs the doors, for this machine is in one or on its way. A journal that cannot be read now
/// changes nothing.
fn is_concerned(app: &'static App, before: bool) -> bool {
    let (is_entering, roster) = group::standing(app);
    is_entering || roster.map_or(before, |roster| roster.is_some())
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
/// group, and those of the tailnet for a contact.
fn wanted(app: &'static App, only: Option<IpAddr>, is_group: bool) -> Vec<(Ipv4Addr, Leads)> {
    let is_home = app.read(|view| settings(view)).is_ok_and(|settings| settings.listen_on_lan);
    let is_awaited = || app.read(|view| contacts::is_awaited(view, Time::now())).unwrap_or_default();
    let is_tailnet = env::var_os("BOITE_TAILNET").is_none_or(|open| open != "0") && (is_group || is_awaited());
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

/// Those for the contacts of the local network. `None` when the firewall of the system is in the way.
async fn near(app: &'static App) -> Option<Vec<Ipv4Addr>> {
    let is_near = app.read(|view| contacts::is_awaited_near(app, view, Time::now())).unwrap_or_default();
    if is_near { contacts::doors(app).await } else { Some(vec![]) }
}

/// The addresses that have a listener of their own.
struct Doors {
    server: &'static Server,
    open: BTreeMap<Ipv4Addr, (Door, Listening)>,
    /// Those that the system did not give, which is said once.
    refused: BTreeSet<Ipv4Addr>,
}

impl Doors {
    async fn set(&mut self, open: &[(Ipv4Addr, Leads)], near: &[Ipv4Addr]) {
        let near = near.iter().map(|address| (*address, Door::Contacts));
        let wanted: BTreeMap<_, _> = near.chain(open.iter().map(|(address, _)| (*address, Door::Everybody))).collect();
        let is_gone = |address: &Ipv4Addr, door: Door| wanted.get(address) != Some(&door);
        let closed: Vec<_> = self.open.extract_if(.., |address, (door, _)| is_gone(address, *door)).collect();
        for (_, (_, door)) in closed {
            door.close().await;
        }
        self.refused.retain(|address| wanted.contains_key(address));
        for (address, door) in wanted {
            let Entry::Vacant(place) = self.open.entry(address) else { continue };
            match TcpListener::bind((address, self.server.info.endpoint.port)).await {
                Ok(listener) => {
                    place.insert((door, Listening::open(self.server, listener, door)));
                    self.refused.remove(&address);
                }
                Err(error) if self.refused.insert(address) => {
                    log!("network: could not listen on {address}: {error}");
                }
                Err(_) => {}
            }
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
