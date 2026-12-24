//! Who really asks behind a proxy of the owner.
//!
//! Everybody who comes through one has its address, and the mistakes of one of them would close the door on all. The
//! doors that are open to anybody read the header it adds. It counts from the end: what is before the first address
//! that is no proxy of the owner may be a lie.

use crate::{App, error::log, settings::settings};
use api::rules::Network;
use hyper::HeaderMap;
use std::{env, net::IpAddr, sync::Once};

/// The list of the environment, which replaces the setting.
const NAMED: &str = "BOITE_TRUSTED_PROXIES";

/// The address behind the owner's proxies, when `peer` is one of them and says it.
pub fn behind(app: &'static App, headers: &HeaderMap, peer: IpAddr) -> Option<IpAddr> {
    let set = env::var(NAMED).ok().filter(|set| !set.trim().is_empty());
    let ours: Vec<String> = match &set {
        Some(set) => named(set),
        None => app.read(|view| settings(view)).ok()?.trusted_proxies.0.into_iter().map(|one| one.0).collect(),
    };
    sender(&ours, peer, &passed(headers))
}

/// All that is said of whom a request comes from, the last word last. A proxy may add a line of its own to those that
/// came with it. One that nobody can read stays a word that is no address.
pub fn passed(headers: &HeaderMap) -> String {
    let lines = headers.get_all("x-forwarded-for").iter();
    lines.map(|line| line.to_str().unwrap_or("?")).collect::<Vec<_>>().join(",")
}

/// Nobody checked these, as a setting is: whoever wrote the name of a proxy is told, once, that it takes an address.
fn named(set: &str) -> Vec<String> {
    static TOLD: Once = Once::new();
    let all = set.split(',').map(|one| one.trim().to_string()).filter(|one| !one.is_empty());
    let (ours, bad): (Vec<_>, Vec<_>) = all.partition(|one| serde_json::from_value::<Network>((&**one).into()).is_ok());
    if !bad.is_empty() {
        TOLD.call_once(|| {
            log!("{NAMED}: {bad:?} ignored; expected IP addresses or ranges, such as 127.0.0.1 or 10.0.0.0/8");
        });
    }
    ours
}

fn sender(ours: &[String], peer: IpAddr, passed: &str) -> Option<IpAddr> {
    let is_ours = |address: IpAddr| ours.iter().any(|range| holds(range, address));
    if !is_ours(peer.to_canonical()) {
        return None;
    }
    // One that nobody can read is worth nothing, and neither is what stands before it.
    passed.rsplit(',').map(address).find(|hop| hop.is_none_or(|hop| !is_ours(hop))).flatten()
}

/// An address as a proxy writes it, which may add a port.
fn address(hop: &str) -> Option<IpAddr> {
    let hop = hop.trim();
    let bare = match hop.strip_prefix('[') {
        Some(hop) => hop.split_once(']')?.0,
        None => hop.rsplit_once(':').filter(|(host, _)| !host.contains(':')).map_or(hop, |(host, _)| host),
    };
    bare.parse::<IpAddr>().ok().map(|address| address.to_canonical())
}

/// Whether an address is `range`, or in it.
fn holds(range: &str, address: IpAddr) -> bool {
    let (first, bits) = range.split_once('/').map_or((range, None), |(first, bits)| (first, bits.parse::<u32>().ok()));
    let far = |bits: Option<u32>, all: u32| all - bits.unwrap_or(all).min(all);
    match (first.parse::<IpAddr>().map(|first| first.to_canonical()), address) {
        (Ok(IpAddr::V4(first)), IpAddr::V4(address)) => {
            (first.to_bits() ^ address.to_bits()).checked_shr(far(bits, 32)).unwrap_or(0) == 0
        }
        (Ok(IpAddr::V6(first)), IpAddr::V6(address)) => {
            (first.to_bits() ^ address.to_bits()).checked_shr(far(bits, 128)).unwrap_or(0) == 0
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hyper::header::HeaderValue;

    #[test]
    fn a_sender_is_the_last_hop_that_no_proxy_of_the_owner_added() {
        let ours = ["10.0.0.0/8", "127.0.0.1", "fd00::/8"].map(String::from);
        let from = |peer: &str, passed| sender(&ours, peer.parse().unwrap(), passed).map(|found| found.to_string());
        assert_eq!(from("10.1.2.3", "198.51.100.7, 203.0.113.9, 10.9.9.9").as_deref(), Some("203.0.113.9"));
        assert_eq!(from("::ffff:127.0.0.1", "[2001:db8::5]:443").as_deref(), Some("2001:db8::5"));
        assert_eq!(from("fd12::1", "203.0.113.9:5000").as_deref(), Some("203.0.113.9"));
        for (peer, passed) in [
            ("192.0.2.4", "203.0.113.9"),
            ("10.1.2.3", "10.2.2.2"),
            ("10.1.2.3", "203.0.113.9, nonsense"),
            ("10.1.2.3", ""),
        ] {
            assert_eq!(from(peer, passed), None, "{peer} {passed}");
        }
        assert!(holds("0.0.0.0/0", "192.0.2.4".parse().unwrap()));
    }

    #[test]
    fn a_proxy_may_add_a_line_of_its_own() {
        let from = |lines: &[&[u8]]| {
            let mut headers = HeaderMap::new();
            for line in lines {
                headers.append("x-forwarded-for", HeaderValue::from_bytes(line).unwrap());
            }
            sender(&["127.0.0.1".into()], "127.0.0.1".parse().unwrap(), &passed(&headers))
        };
        let real = "203.0.113.9".parse().ok();
        assert_eq!(from(&[b"198.51.100.7", b"203.0.113.9"]), real);
        assert_eq!(from(&[b"198.51.100.7", b"203.0.113.9, 127.0.0.1"]), real);
        assert_eq!(from(&[b"198.51.100.7", b"\xff"]), None);
    }
}
