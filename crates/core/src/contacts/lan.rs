//! Contacts on the same local network, for two people who sit together and share no Tailscale.
//!
//! The owner asks for it: such an invitation is of a second version, which an older Boite refuses rather than call an
//! address that leads elsewhere on another network. The door it opens answers what contacts ask and nothing else, to
//! addresses of a local network only, for as long as an invitation is out or somebody came by one. The other side
//! calls only while it is in that network itself.

use super::{JOIN, Known, LINK, invite, is_on, list};
use crate::{
    App,
    devices::firewall,
    error::{Error, Result},
    group, order, policy,
    server::rank,
    store::Db,
};
use api::{
    Time,
    contacts::{Lan, LanBlock, Role},
    devices::FirewallState,
    policy::Rule,
};
use host::network::{Address, Leads};
use std::{
    net::{IpAddr, Ipv4Addr},
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
    time::Duration,
};
use tokio::time::timeout;
use url::Url;

const PRIVATE: &str = "expected http to a private IPv4 address (10/8, 172.16/12, 192.168/16) with its port";
/// How long a door may take to open: Windows is asked about its firewall first.
const LIMIT: Duration = Duration::from_secs(20);

/// Invitations that are being made: the door opens before the link names it.
#[derive(Default)]
pub struct Held(AtomicUsize);

/// Keeps the door open for as long as it lives.
pub struct Hold(&'static App);

impl Drop for Hold {
    fn drop(&mut self) {
        self.0.contacts.held.0.fetch_sub(1, Relaxed);
        self.0.reach.asked.notify_one();
    }
}

/// The addresses of this machine in a home or an office.
fn networks() -> Vec<Address> {
    let mut found = host::network::addresses().unwrap_or_default();
    found.retain(|address| address.leads == Leads::Home);
    order::by_key(&mut found, |address| rank(&address.ip));
    found
}

/// Whether somebody of the local network may call this machine.
pub fn is_awaited(app: &App, db: &Db, now: Time) -> Result<bool> {
    if policy::forbids(Rule::NetworkLan) || !is_on(db) {
        return Ok(false);
    }
    let calls = |known: &Known| known.role == Role::Host && known.lan;
    Ok(app.contacts.held.0.load(Relaxed) > 0
        || list(db)?.iter().any(calls)
        || invite::open(db, now)?.values().any(|open| open.lan))
}

/// Where the door for them is to open. `None` when the firewall of the system is in the way.
pub async fn doors(app: &App) -> Option<Vec<Ipv4Addr>> {
    let is_shut = cfg!(windows)
        && !firewall::status(app)
            .await
            .is_ok_and(|it| matches!(it.state, FirewallState::Ready | FirewallState::Unsupported));
    (!is_shut).then(|| networks().into_iter().map(|network| network.ip).collect())
}

/// Whether that door answers this.
pub fn lets_in(path: &str, from: IpAddr) -> bool {
    [JOIN, LINK, group::ASK].contains(&path) && matches!(from.to_canonical(), IpAddr::V4(from) if from.is_private())
}

/// Where an invitation would lead now, or why none can be made.
pub fn state(app: &App) -> Lan {
    let blocked = |why| Lan { url: None, blocked: Some(why) };
    if policy::forbids(Rule::NetworkLan) {
        return blocked(LanBlock::Policy);
    }
    let doors = app.reach.contacts.borrow();
    if doors.is_told {
        return blocked(LanBlock::Bound);
    }
    if doors.is_shut {
        return blocked(LanBlock::Firewall);
    }
    match doors.open.first().copied().or_else(|| networks().first().map(|network| network.ip)) {
        Some(address) => Lan { url: Some(url_of(app, address)), blocked: None },
        None => blocked(LanBlock::None),
    }
}

fn url_of(app: &App, address: Ipv4Addr) -> String {
    app.url.replace("127.0.0.1", &address.to_string())
}

/// Where a contact of the local network finds this machine, while the door is open.
pub fn url(app: &App) -> Option<String> {
    app.reach.contacts.borrow().open.first().map(|address| url_of(app, *address))
}

/// Opens the door for an invitation, and gives its address.
pub async fn open(app: &'static App) -> Result<(String, Hold)> {
    match state(app).blocked {
        // The firewall may have been changed since: it is asked again.
        None | Some(LanBlock::Firewall) => {}
        Some(why) => return Err(refused(why)),
    }
    app.contacts.held.0.fetch_add(1, Relaxed);
    let hold = Hold(app);
    let mut doors = app.reach.contacts.subscribe();
    app.reach.contacts.send_modify(|doors| doors.is_shut = false);
    app.reach.asked.notify_one();
    let _ = timeout(LIMIT, doors.wait_for(|doors| doors.is_shut || !doors.open.is_empty())).await;
    let state = state(app);
    match (url(app), state.blocked) {
        (Some(url), _) => Ok((url, hold)),
        (None, Some(why)) => Err(refused(why)),
        (None, None) => {
            let url = state.url.unwrap_or_else(|| "the local network".into());
            let why = format!("could not listen on {url}; see the log, then invite again");
            Err(Error::Unavailable(format!("contacts.invite: {why}")))
        }
    }
}

fn refused(why: LanBlock) -> Error {
    Error::Unavailable(format!(
        "contacts.invite: {}",
        match why {
            LanBlock::Policy => "the admin policy keeps this machine off the local network (network.lan)",
            LanBlock::Bound =>
                "this Boite answers only on the address it was started on; start it without --host to invite on the \
                 local network",
            LanBlock::Firewall =>
                "Windows keeps the local network closed; allow Boite on private networks, or mark this network private \
                 in Windows settings, then invite again",
            LanBlock::None =>
                "this machine has no private local network address (Wi-Fi or Ethernet at home or in an office); connect \
                 it to one, then invite again",
        }
    ))
}

/// Whether an address is of a local network, in the clear: only an invitation for one may lead there.
pub fn is_local(origin: &str) -> bool {
    private(origin).is_some_and(|address| address.is_private())
}

fn private(origin: &str) -> Option<Ipv4Addr> {
    let url = Url::parse(origin).ok().filter(|url| url.scheme() == "http")?;
    url.host_str()?.parse().ok()
}

/// Where such an invitation leads: numbers only, since a name leads wherever the network says. This very machine is
/// one too.
pub fn origin(text: &str, field: &str) -> Result<String> {
    let wrong = |why: &str| Err(Error::Invalid(format!("{field}: {why}")));
    let Some(url) = Url::parse(text).ok().filter(|_| text.len() <= 2048) else { return wrong(PRIVATE) };
    let is_bare = url.path() == "/" && url.query().is_none() && url.fragment().is_none();
    if !is_bare || !url.username().is_empty() || url.password().is_some() {
        return wrong("expected an origin without credentials, path, query or fragment");
    }
    let is_one = private(text).is_some_and(|address| address.is_private() || address == Ipv4Addr::LOCALHOST);
    if !is_one || url.port().is_none() {
        return wrong(PRIVATE);
    }
    Ok(url.origin().ascii_serialization())
}

/// Refuses an address of a network that this machine is not in now: another one answers there.
pub fn check(origin: &str, field: &str) -> Result<()> {
    let Some(there) = private(origin).filter(Ipv4Addr::is_private) else { return Ok(()) };
    if networks().iter().any(|network| holds((network.ip, network.mask), there)) {
        return Ok(());
    }
    Err(Error::Unavailable(format!(
        "{field}: {there} is on a private network this machine is not on now; connect it to the same Wi-Fi or wired \
         network as the other machine, then try again"
    )))
}

/// A mask that takes in several of the private ranges is none of a home.
fn holds((own, mask): (Ipv4Addr, Ipv4Addr), there: Ipv4Addr) -> bool {
    mask.octets()[0] == 255 && own & mask == there & mask
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_invitation_leads_into_a_local_network_by_numbers() {
        for good in ["http://192.168.1.30:4317", "http://10.0.0.2:4317", "http://172.31.0.1:1", "http://127.0.0.1:7337"]
        {
            assert_eq!(origin(good, "link.url").unwrap(), good);
        }
        for bad in [
            "",
            "https://192.168.1.30:4317",
            "http://192.168.1.30",
            "http://desk.local:4317",
            "http://100.64.0.1:4317",
            "http://203.0.113.4:4317",
            "http://172.32.0.1:4317",
            "http://[fd00::1]:4317",
            "http://192.168.1.30:4317/a",
        ] {
            assert!(origin(bad, "link.url").is_err(), "{bad}");
        }
        let at = |text: &str| text.parse::<Ipv4Addr>().unwrap();
        assert!(holds((at("192.168.1.4"), at("255.255.255.0")), at("192.168.1.30")));
        assert!(!holds((at("192.168.1.4"), at("255.255.255.0")), at("192.168.2.30")));
        assert!(!holds((at("10.0.0.1"), at("0.0.0.0")), at("192.168.2.30")));
    }

    #[test]
    fn the_door_answers_contacts_from_a_local_network() {
        let from = |text: &str| text.parse::<IpAddr>().unwrap();
        assert!(lets_in(JOIN, from("192.168.1.4")) && lets_in(LINK, from("::ffff:10.0.0.4")));
        assert!(!lets_in("/rpc", from("192.168.1.4")) && !lets_in("/", from("192.168.1.4")));
        assert!(!lets_in(JOIN, from("203.0.113.4")) && !lets_in(JOIN, from("::1")));
    }
}
