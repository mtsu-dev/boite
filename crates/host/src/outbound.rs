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

    /// Helper invoked inside an isolated network namespace by [`tracks_default_route_and_ignores_unrelated_interface`].
    #[cfg(target_os = "linux")]
    #[test]
    fn print_outbound_probe() {
        if std::env::var_os("BOITE_TEST_PRINT_OUTBOUND").is_some() {
            println!("OUTBOUND={}", serde_json::to_string(&outbound()).unwrap());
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
        let script = r#"
            set -eu
            probe() {
                "$1" --exact outbound::tests::print_outbound_probe --nocapture | sed -n 's/^OUTBOUND=//p'
            }
            ip link set lo up
            ip link add eth0 type dummy
            ip addr add 198.18.1.2/24 dev eth0
            ip -6 addr add 2001:db8:1::2/64 dev eth0 nodad
            ip link set eth0 up
            ip route add default dev eth0
            ip -6 route add default dev eth0
            probe "$1"

            # An unrelated container/VM bridge must not alter the outbound address.
            ip link add docker99 type dummy
            ip addr add 172.31.0.1/24 dev docker99
            ip link set docker99 up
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
            .env_remove("BOITE_OUTBOUND_FILE")
            .output()
            .unwrap();
        assert!(output.status.success(), "netns probe failed: {}", String::from_utf8_lossy(&output.stderr));
        let seen: Vec<Outbound> =
            String::from_utf8_lossy(&output.stdout).lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        let initial = Outbound { v4: Some(Ipv4Addr::new(198, 18, 1, 2)), v6: Some("2001:db8:1::2".parse().unwrap()) };
        let switched = Outbound { v4: Some(Ipv4Addr::new(198, 18, 2, 2)), v6: None };
        assert_eq!(seen, [initial, initial, switched, Outbound::default()]);
    }
}
