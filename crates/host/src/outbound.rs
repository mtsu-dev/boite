//! The local source addresses the routing table picks for outbound traffic.
//!
//! Connecting a UDP socket to a unicast destination outside this machine does not send any packet: the kernel looks up
//! its default route and binds the socket to the source address it would use. Works on Linux, macOS and Windows with no
//! polling, and ignores unrelated container or virtual machine interfaces as long as they do not become the default
//! route.

use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6, UdpSocket};

/// Documentation addresses (RFC 5737, RFC 3849) outside any local network and unlikely to have `/32` bypass routes.
const PROBE_V4: SocketAddr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(198, 51, 100, 1), 443));
const PROBE_V6: SocketAddr =
    SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::new(0x2001, 0x0db8, 0, 0, 0, 0, 0, 1), 443, 0, 0));

/// The local IPv4 and IPv6 source addresses selected for the default outbound route.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outbound {
    pub v4: Option<Ipv4Addr>,
    pub v6: Option<Ipv6Addr>,
}

impl Outbound {
    /// Whether moving from `self` (recorded when an agent opened) to `now` may have broken an open connection.
    ///
    /// - A family that was absent (`None`) at open had no connection to break; call [`Self::learn`] once it appears so
    ///   a later change or loss is detected.
    /// - Any IPv4 source change or loss invalidates.
    /// - An IPv6 loss or `/64` prefix change invalidates; a temporary address rotation within the same `/64` does not
    ///   as long as the old address is still boundable locally (deprecated addresses keep serving existing sockets).
    #[must_use]
    pub fn changed_to(self, now: Self) -> bool {
        self.changed_to_with(now, can_bind_v6)
    }

    fn changed_to_with(self, now: Self, still_local_v6: impl Fn(Ipv6Addr) -> bool) -> bool {
        let v4_changed = matches!((self.v4, now.v4), (Some(old), new) if new != Some(old));
        let v6_changed = match (self.v6, now.v6) {
            (None, _) => false,
            (Some(old), Some(new)) if old == new => false,
            (Some(old), Some(new)) if same_prefix_64(old, new) && still_local_v6(old) => false,
            (Some(_), _) => true,
        };
        v4_changed || v6_changed
    }

    /// Records any address family that was absent at open once it becomes available.
    pub fn learn(&mut self, now: Self) {
        if self.v4.is_none() {
            self.v4 = now.v4;
        }
        if self.v6.is_none() {
            self.v6 = now.v6;
        }
    }
}

/// Queries the kernel routing table for the current outbound IPv4 and IPv6 source addresses.
///
/// In debug builds, `BOITE_OUTBOUND_FILE` overrides the lookup with whitespace-separated addresses from that file so
/// integration tests can switch routes without touching any network interface.
#[must_use]
pub fn outbound() -> Outbound {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("BOITE_OUTBOUND_FILE") {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        return parse_override(&text);
    }
    Outbound { v4: source_v4(), v6: source_v6() }
}

fn source_v4() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0))).ok()?;
    socket.connect(PROBE_V4).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_unspecified() => Some(ip),
        _ => None,
    }
}

fn source_v6() -> Option<Ipv6Addr> {
    let socket = UdpSocket::bind(SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::UNSPECIFIED, 0, 0, 0))).ok()?;
    socket.connect(PROBE_V6).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V6(ip) if !ip.is_unspecified() => Some(ip),
        _ => None,
    }
}

fn can_bind_v6(ip: Ipv6Addr) -> bool {
    #[cfg(debug_assertions)]
    if std::env::var_os("BOITE_OUTBOUND_FILE").is_some() {
        return false;
    }
    UdpSocket::bind(SocketAddr::V6(SocketAddrV6::new(ip, 0, 0, 0))).is_ok()
}

const fn same_prefix_64(a: Ipv6Addr, b: Ipv6Addr) -> bool {
    let (a, b) = (a.segments(), b.segments());
    a[0] == b[0] && a[1] == b[1] && a[2] == b[2] && a[3] == b[3]
}

#[cfg(any(debug_assertions, test))]
fn parse_override(text: &str) -> Outbound {
    let mut found = Outbound::default();
    for token in text.split_whitespace() {
        match token.parse::<IpAddr>() {
            Ok(IpAddr::V4(ip)) if found.v4.is_none() => found.v4 = Some(ip),
            Ok(IpAddr::V6(ip)) if found.v6.is_none() => found.v6 = Some(ip),
            _ => {}
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outbound_is_stable_across_calls() {
        assert_eq!(outbound(), outbound());
    }

    #[test]
    fn parses_override_addresses() {
        assert_eq!(parse_override(""), Outbound::default());
        assert_eq!(parse_override("198.18.1.2\n"), Outbound { v4: Some(Ipv4Addr::new(198, 18, 1, 2)), v6: None });
        assert_eq!(parse_override("2001:db8:1::2"), Outbound { v4: None, v6: Some("2001:db8:1::2".parse().unwrap()) });
        assert_eq!(
            parse_override("not-an-ip 198.18.1.2 2001:db8:1::2 198.18.2.2"),
            Outbound { v4: Some(Ipv4Addr::new(198, 18, 1, 2)), v6: Some("2001:db8:1::2".parse().unwrap()) }
        );
    }

    #[test]
    fn compares_ipv4_ipv6_rotation_and_late_families() {
        let v4_a = Ipv4Addr::new(198, 18, 1, 2);
        let v4_b = Ipv4Addr::new(198, 18, 2, 2);
        let v6_a1: Ipv6Addr = "2001:db8:1::1111".parse().unwrap();
        let v6_a2: Ipv6Addr = "2001:db8:1::2222".parse().unwrap();
        let v6_b: Ipv6Addr = "2001:db8:2::1111".parse().unwrap();

        // Late IPv6 arrival does not break existing IPv4 sockets, and is learned for later checks.
        let mut opened = Outbound { v4: Some(v4_a), v6: None };
        let dual = Outbound { v4: Some(v4_a), v6: Some(v6_a1) };
        assert!(!opened.changed_to_with(dual, |_| false));
        opened.learn(dual);
        assert_eq!(opened, dual);
        assert!(opened.changed_to_with(Outbound { v4: Some(v4_a), v6: None }, |_| true));

        // Same /64 temporary IPv6 rotation stays valid while the old address is still boundable locally.
        let rotated = Outbound { v4: Some(v4_a), v6: Some(v6_a2) };
        assert!(!opened.changed_to_with(rotated, |ip| ip == v6_a1));
        assert!(opened.changed_to_with(rotated, |_| false));

        // Different /64 prefix always invalidates, even if the old address remains on another interface.
        let other_net = Outbound { v4: Some(v4_a), v6: Some(v6_b) };
        assert!(opened.changed_to_with(other_net, |_| true));

        // IPv4 change or loss always invalidates.
        assert!(opened.changed_to_with(Outbound { v4: Some(v4_b), v6: Some(v6_a1) }, |_| true));
        assert!(opened.changed_to_with(Outbound { v4: None, v6: Some(v6_a1) }, |_| true));
    }

    /// Helper invoked inside an isolated network namespace by [`tracks_default_route_and_ignores_unrelated_interface`].
    #[cfg(target_os = "linux")]
    #[test]
    fn print_outbound_probe() {
        if std::env::var_os("BOITE_TEST_PRINT_OUTBOUND").is_some() {
            let current = outbound();
            let rotated = std::env::var("BOITE_TEST_COMPARE_FROM")
                .ok()
                .and_then(|raw| serde_json::from_str::<Outbound>(&raw).ok())
                .map(|from| from.changed_to(current));
            println!("OUTBOUND={} CHANGED={rotated:?}", serde_json::to_string(&current).unwrap());
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn tracks_default_route_and_ignores_unrelated_interface() {
        use std::process::Command;

        let ok = Command::new("unshare")
            .args(["-Urn", "sh", "-c", "command -v ip >/dev/null"])
            .status()
            .is_ok_and(|status| status.success());
        if !ok {
            return;
        }
        let exe = std::env::current_exe().unwrap();
        let initial_json = serde_json::to_string(&Outbound {
            v4: Some(Ipv4Addr::new(198, 18, 1, 2)),
            v6: Some("2001:db8:1::1111".parse().unwrap()),
        })
        .unwrap();
        let script = r#"
            set -eu
            probe() {
                "$1" --exact outbound::tests::print_outbound_probe --nocapture | sed -n 's/^OUTBOUND=//p'
            }
            ip link set lo up
            ip link add eth0 type dummy
            ip addr add 198.18.1.2/24 dev eth0
            ip -6 addr add 2001:db8:1::1111/64 dev eth0 nodad
            ip link set eth0 up
            ip route add default dev eth0
            ip -6 route add default dev eth0
            probe "$1"

            # An unrelated container/VM bridge must not alter the outbound address.
            ip link add docker99 type dummy
            ip addr add 172.31.0.1/24 dev docker99
            ip link set docker99 up
            probe "$1"

            # IPv6 temporary address rotation within the same /64 keeps the old address deprecated and boundable.
            ip -6 addr change 2001:db8:1::1111/64 dev eth0 preferred_lft 0
            ip -6 addr add 2001:db8:1::2222/64 dev eth0 nodad
            probe "$1"

            # Removing the deprecated address invalidates the old IPv6 even on the same /64.
            ip -6 addr del 2001:db8:1::1111/64 dev eth0
            probe "$1"

            # Switching the default route to a tunnel changes the outbound address.
            ip link add tun0 type dummy
            ip addr add 198.18.2.2/24 dev tun0
            ip link set tun0 up
            ip route replace default dev tun0
            ip -6 route del default
            probe "$1"

            # Losing the default route altogether clears both addresses.
            ip route del default
            probe "$1"
        "#;
        let output = Command::new("unshare")
            .args(["-Urn", "sh", "-c", script, "sh"])
            .arg(&exe)
            .env("BOITE_TEST_PRINT_OUTBOUND", "1")
            .env("BOITE_TEST_COMPARE_FROM", &initial_json)
            .env_remove("BOITE_OUTBOUND_FILE")
            .output()
            .unwrap();
        assert!(output.status.success(), "netns probe failed: {}", String::from_utf8_lossy(&output.stderr));
        let seen: Vec<(Outbound, bool)> = String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(|line| {
                let (json, rest) = line.split_once(" CHANGED=").unwrap();
                let changed = match rest {
                    "Some(true)" => true,
                    "Some(false)" => false,
                    other => panic!("unexpected CHANGED={other}"),
                };
                (serde_json::from_str(json).unwrap(), changed)
            })
            .collect();
        let initial =
            Outbound { v4: Some(Ipv4Addr::new(198, 18, 1, 2)), v6: Some("2001:db8:1::1111".parse().unwrap()) };
        let rotated =
            Outbound { v4: Some(Ipv4Addr::new(198, 18, 1, 2)), v6: Some("2001:db8:1::2222".parse().unwrap()) };
        let switched = Outbound { v4: Some(Ipv4Addr::new(198, 18, 2, 2)), v6: None };
        assert_eq!(
            seen,
            [
                (initial, false),
                (initial, false),
                (rotated, false),
                (rotated, true),
                (switched, true),
                (Outbound::default(), true),
            ]
        );
    }
}
