//! The other addresses of this machine: open while the owner wants its network to reach it, or a group or a contact its
//! tailnet, and told when they change.
//!
//! Each address has a listener of its own beside the one of the loopback, on the same port. So nothing restarts when
//! the setting or the network changes, and whoever came through a door that closes is sent away.

use super::Server;
use crate::{contacts, error::log, group, policy, settings::settings};
use api::{Time, devices::NetworkChanged, policy::Rule};
use futures_util::{FutureExt, StreamExt};
use if_watch::tokio::IfWatcher;
use parking_lot::Mutex;
use std::{
    collections::{BTreeMap, BTreeSet, btree_map::Entry},
    env,
    net::{IpAddr, Ipv4Addr},
    time::Duration,
};
use tokio::{
    net::TcpListener,
    sync::{Notify, watch},
    task::JoinHandle,
    time::sleep,
};

/// How long to wait after something the system refused.
const BREATH: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct Reach {
    /// Rung when the settings change.
    pub asked: Notify,
    /// The addresses that are open now, the likeliest to be the home's network first.
    open: Mutex<Vec<Ipv4Addr>>,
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

/// Follows the setting and the addresses for as long as the core runs.
pub async fn follow(server: &'static Server) {
    let app = server.app;
    let mut network = match IfWatcher::new() {
        Ok(network) => network,
        Err(error) => return log!("network: its addresses cannot be read: {error}"),
    };
    let mut doors: BTreeMap<Ipv4Addr, Listening> = BTreeMap::new();
    let mut told = None;
    loop {
        // Several addresses change together.
        while network.next().now_or_never().flatten().is_some_and(|change| change.is_ok()) {}
        let addresses: BTreeSet<IpAddr> =
            network.iter().map(|net| net.addr()).filter(|address| !address.is_loopback()).collect();
        let is_home = app.read(|view| settings(view)).is_ok_and(|settings| settings.listen_on_lan);
        let is_group = group::is_in(app) && !policy::forbids(Rule::NetworkGroups);
        let is_awaited = || app.read(|view| contacts::is_awaited(view, Time::now())).unwrap_or_default();
        let is_tailnet_open = env::var_os("BOITE_TAILNET").is_none_or(|open| open != "0") && (is_group || is_awaited());
        let wanted = addresses.iter().filter_map(|address| match address {
            IpAddr::V4(address) if is_home && !address.is_link_local() => Some(*address),
            IpAddr::V4(address) if is_tailnet_open && is_tailnet(*address) => Some(*address),
            _ => None,
        });
        let wanted: BTreeSet<Ipv4Addr> = wanted.collect();
        let closed: Vec<_> = doors.extract_if(.., |address, _| !wanted.contains(address)).collect();
        for (_, door) in closed {
            door.close().await;
        }
        for address in wanted {
            if let Entry::Vacant(door) = doors.entry(address) {
                match TcpListener::bind((address, server.info.endpoint.port)).await {
                    Ok(listener) => drop(door.insert(Listening::open(server, listener))),
                    Err(error) => log!("network: could not listen on {address}: {error}"),
                }
            }
        }
        let mut open: Vec<Ipv4Addr> = doors.keys().copied().collect();
        open.sort_by_key(rank);
        let now = Some((addresses, open));
        if now != told {
            let (addresses, open) = now.as_ref().expect("it was just read");
            app.reach.open.lock().clone_from(open);
            let addresses = addresses.iter().map(ToString::to_string).collect();
            app.hub.lock().emit(&NetworkChanged { addresses });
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
fn is_tailnet(address: Ipv4Addr) -> bool {
    matches!(address.octets(), [100, 64..=127, ..])
}

/// A box at home gives addresses in 192.168, and containers and virtual machines make theirs in 172.16.
fn rank(address: &Ipv4Addr) -> u8 {
    match address.octets() {
        [192, 168, ..] => 0,
        [10, ..] => 1,
        [172, 16..=31, ..] => 3,
        _ => 2,
    }
}
