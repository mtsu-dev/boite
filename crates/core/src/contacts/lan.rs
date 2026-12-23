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
    group, policy,
    server::rank,
    store::Db,
};
use api::{
    Time,
    contacts::{Lan, LanBlock, Role},
    devices::FirewallState,
    policy::Rule,
};
use if_addrs::{IfAddr, get_if_addrs};
use std::{
    net::{IpAddr, Ipv4Addr},
    path::Path,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
    time::Duration,
};
use tokio::time::timeout;
use url::Url;

const PRIVATE: &str = "expected http to a private IPv4 address (10/8, 172.16/12, 192.168/16) with its port";
/// How long a door may take to open: Windows is asked about its firewall first.
const LIMIT: Duration = Duration::from_secs(20);
/// Where Linux says what an adapter is.
const ADAPTERS: &str = "/sys/class/net";
/// What containers, virtual machines and tunnels call theirs. Nobody sits at the other end of one.
const VIRTUAL: [&str; 24] = [
    "docker",
    "br-",
    "veth",
    "virbr",
    "lxcbr",
    "lxdbr",
    "incusbr",
    "cni",
    "podman",
    "flannel",
    "vethernet",
    "vboxnet",
    "virtualbox",
    "vmnet",
    "vmware",
    "tailscale",
    "utun",
    "zt",
    "zerotier",
    "wg",
    "tun",
    "tap",
    "bridge0",
    "bridge1",
];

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

/// The addresses of this machine in a home or an office, each with the mask of its network.
fn networks() -> Vec<(Ipv4Addr, Ipv4Addr)> {
    let all = get_if_addrs().unwrap_or_default();
    let names: Vec<_> = all.iter().map(|adapter| adapter.name.clone()).collect();
    let is_real = real(Path::new(ADAPTERS), &names);
    let own = |adapter: if_addrs::Interface| match adapter.addr {
        IfAddr::V4(at) if at.ip.is_private() && is_real(&adapter.name) => Some((at.ip, at.netmask)),
        IfAddr::V4(_) | IfAddr::V6(_) => None,
    };
    let mut found: Vec<_> = all.into_iter().filter_map(own).collect();
    found.sort_by_key(|(address, _)| rank(address));
    found
}

/// Tells an adapter that leads to a network from one that leads to a container or through a tunnel. On Linux that is
/// one made of metal, or a bridge that one belongs to. A machine that has none is a virtual one itself, and goes by
/// their names as other systems do.
fn real<'a>(adapters: &'a Path, names: &[String]) -> impl Fn(&str) -> bool + use<'a> {
    let has = |name: &str, what: &str| adapters.join(name).join(what).exists();
    let is_metal = names.iter().any(|name| has(name, "device"));
    move |name| {
        let has = |name: &str, what: &str| adapters.join(name).join(what).exists();
        if is_metal {
            let ports = adapters.join(name).join("brif").read_dir().into_iter().flatten().flatten();
            return has(name, "device")
                || ports.into_iter().any(|port| has(&port.file_name().to_string_lossy(), "device"));
        }
        let plain = name.to_lowercase();
        !VIRTUAL.iter().any(|virtual_one| plain.starts_with(virtual_one))
            && !has(name, "bridge")
            && !has(name, "tun_flags")
    }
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
    (!is_shut).then(|| networks().into_iter().map(|(address, _)| address).collect())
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
    match doors.open.first().copied().or_else(|| networks().first().map(|(address, _)| *address)) {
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
    if networks().iter().any(|network| holds(*network, there)) {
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
    use std::{env, fs};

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

    #[test]
    fn a_container_is_no_network_of_a_home() {
        let root = env::temp_dir().join(format!("boite-adapters-{}", std::process::id()));
        let make = |path: &str| fs::create_dir_all(root.join(path)).unwrap();
        ["wlan0/device", "docker0/bridge", "docker0/brif/veth1", "veth1", "br0/bridge", "br0/brif/eth0", "eth0/device"]
            .iter()
            .for_each(|path| make(path));
        let names = |all: &[&str]| all.iter().map(ToString::to_string).collect::<Vec<_>>();
        let is_real = real(&root, &names(&["wlan0", "docker0", "br0", "wg0"]));
        assert!(is_real("wlan0") && is_real("br0"));
        assert!(!is_real("docker0") && !is_real("wg0") && !is_real("veth1"));
        make("ens3");
        make("tun9/tun_flags");
        let is_real = real(&root, &names(&["ens3", "docker0", "tun9"]));
        assert!(is_real("ens3") && !is_real("docker0") && !is_real("tun9") && !is_real("wg0"));
        fs::remove_dir_all(&root).unwrap();
        // Another system says nothing there.
        let is_real = real(Path::new("/nowhere"), &names(&["en0"]));
        assert!(is_real("en0") && is_real("Wi-Fi") && !is_real("utun3") && !is_real("vEthernet (WSL)"));
    }
}
