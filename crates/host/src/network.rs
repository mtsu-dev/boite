//! The networks that this machine is on.

use crate::os;
use if_addrs::{IfAddr, Interface, get_if_addrs};
use std::{
    collections::BTreeSet,
    io,
    net::{IpAddr, Ipv4Addr},
};

/// An address of this machine that others may reach.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    pub adapter: String,
    pub ip: Ipv4Addr,
    pub mask: Ipv4Addr,
    pub leads: Leads,
}

/// Where an address leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Leads {
    /// To the machines of the owner's tailnet, wherever they are.
    Tailnet,
    /// To the network of a home or an office.
    Home,
    /// To guests of this machine, another tunnel, or anybody.
    Elsewhere,
}

/// What a program that makes networks of its own calls its adapters: containers, virtual machines, tunnels.
const MADE: [&str; 22] = [
    "br-",
    "cni",
    "docker",
    "flannel",
    "incusbr",
    "lxcbr",
    "lxdbr",
    "podman",
    "tailscale",
    "tap",
    "tun",
    "utun",
    "veth",
    "vethernet",
    "virbr",
    "virtualbox",
    "vboxnet",
    "vmnet",
    "vmware",
    "wg",
    "zerotier",
    "zt",
];

/// Every address of this machine but those of the loopback, and when they change.
pub struct Own {
    heard: os::Addresses,
    now: BTreeSet<(IpAddr, u8)>,
}

impl Own {
    pub fn open() -> io::Result<Self> {
        // It hears first and looks next: what comes in between is heard.
        Ok(Self { heard: os::Addresses::open()?, now: own()? })
    }

    pub fn now(&self) -> impl Iterator<Item = IpAddr> {
        self.now.iter().map(|(ip, _)| *ip)
    }

    /// Returns once they are others. A network says the same ones again and again.
    pub async fn changed(&mut self) -> io::Result<()> {
        loop {
            self.heard.next().await?;
            let now = own()?;
            if now != self.now {
                self.now = now;
                return Ok(());
            }
        }
    }
}

/// Each with how long its network is.
fn own() -> io::Result<BTreeSet<(IpAddr, u8)>> {
    let length = |one: &Interface| match &one.addr {
        IfAddr::V4(own) => own.prefixlen,
        IfAddr::V6(own) => own.prefixlen,
    };
    Ok(get_if_addrs()?.iter().filter(|one| !one.is_loopback()).map(|one| (one.ip(), length(one))).collect())
}

/// The addresses that this machine has now.
pub fn addresses() -> io::Result<Vec<Address>> {
    let all = get_if_addrs()?;
    let is_real = os::adapters(is_made);
    Ok(all.iter().filter(|one| !one.is_loopback()).filter_map(|one| address(one, &all, &*is_real)).collect())
}

fn address(one: &Interface, all: &[Interface], is_real: &dyn Fn(&str) -> bool) -> Option<Address> {
    let IfAddr::V4(own) = &one.addr else { return None };
    let leads = match own.ip.octets() {
        [100, 64..=127, ..] if is_tailscale(&one.name, all) => Leads::Tailnet,
        _ if own.ip.is_private() && is_real(&one.name) => Leads::Home,
        _ => Leads::Elsewhere,
    };
    Some(Address { adapter: one.name.clone(), ip: own.ip, mask: own.netmask, leads })
}

/// A carrier and other tunnels give addresses of the same range, so the name of the adapter has to say it. Where that
/// is a number, as on macOS, the other address that Tailscale gives does.
fn is_tailscale(name: &str, all: &[Interface]) -> bool {
    let is_numbered =
        ["utun", "tun"].iter().any(|kind| name.strip_prefix(kind).is_some_and(|rest| rest.parse::<u32>().is_ok()));
    let has_its_own = || {
        all.iter().filter(|other| other.name == name).any(|other| match &other.addr {
            IfAddr::V6(own) => matches!(own.ip.segments(), [0xfd7a, 0x115c, 0xa1e0, ..]),
            IfAddr::V4(_) => false,
        })
    };
    name.to_lowercase().starts_with("tailscale") || is_numbered && has_its_own()
}

fn is_made(name: &str) -> bool {
    let name = name.to_lowercase();
    let is_bridge =
        name.strip_prefix("bridge").is_some_and(|rest| rest.starts_with(|next: char| next.is_ascii_digit()));
    is_bridge || MADE.iter().any(|made| name.starts_with(made))
}

#[cfg(test)]
mod tests {
    use super::*;
    use if_addrs::{IfOperStatus, Ifv4Addr, Ifv6Addr};
    use std::net::{IpAddr, Ipv6Addr};

    fn interface(name: &str, ip: &str) -> Interface {
        let addr = match ip.parse().unwrap() {
            IpAddr::V4(ip) => IfAddr::V4(Ifv4Addr { ip, netmask: Ipv4Addr::BROADCAST, prefixlen: 32, broadcast: None }),
            IpAddr::V6(ip) => {
                IfAddr::V6(Ifv6Addr { ip, netmask: Ipv6Addr::UNSPECIFIED, prefixlen: 128, broadcast: None })
            }
        };
        Interface {
            name: name.into(),
            addr,
            index: None,
            oper_status: IfOperStatus::Up,
            is_p2p: false,
            #[cfg(windows)]
            adapter_name: String::new(),
        }
    }

    #[test]
    fn an_address_leads_where_its_adapter_does() {
        let all = [
            ("eth0", "192.168.1.20", Leads::Home),
            ("Wi-Fi", "172.20.10.4", Leads::Home),
            ("eth1", "203.0.113.9", Leads::Elsewhere),
            ("eth1", "169.254.3.4", Leads::Elsewhere),
            ("docker0", "172.17.0.1", Leads::Elsewhere),
            ("vEthernet (WSL)", "172.30.0.1", Leads::Elsewhere),
            ("ZeroTier One [8056c2e21c000001]", "10.147.17.5", Leads::Elsewhere),
            ("bridge100", "192.168.64.1", Leads::Elsewhere),
            ("bridges", "192.168.65.1", Leads::Home),
            ("tailscale0", "100.101.102.103", Leads::Tailnet),
            ("Tailscale", "100.64.0.1", Leads::Tailnet),
            ("utun4", "100.90.1.1", Leads::Tailnet),
            ("utun5", "100.90.1.2", Leads::Elsewhere),
            ("wwan0", "100.72.1.1", Leads::Elsewhere),
        ];
        let mut interfaces: Vec<_> = all.iter().map(|(name, ip, _)| interface(name, ip)).collect();
        interfaces.push(interface("utun4", "fd7a:115c:a1e0::1"));
        interfaces.push(interface("wwan0", "fd7a:115c:a1e0::2"));
        for (one, (name, ip, leads)) in interfaces.iter().zip(all) {
            let found = address(one, &interfaces, &|name| !is_made(name)).unwrap();
            assert_eq!((found.leads, found.ip.to_string().as_str()), (leads, ip), "{name}");
        }
    }
}
