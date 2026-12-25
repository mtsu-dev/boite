//! Whether somebody on the way can read what a distant client says.
//!
//! This core speaks plain HTTP. What hides a client is what stands before it: the tailnet, or a program of this
//! machine that took it in over HTTPS. Each shows in where the connection comes from and in what it asked for.

use super::reach::is_tailnet;
use std::net::IpAddr;

/// How a client that is not on this machine came.
pub struct Way<'a> {
    pub from: IpAddr,
    /// The name it asked for, and the page that asked.
    pub host: Option<&'a str>,
    pub page: Option<&'a str>,
    /// What the machine of the group that carries it says of its own part of the way.
    pub relayed: Option<&'a str>,
    /// Whether this machine has an adapter of Tailscale.
    pub is_member: bool,
}

/// `public` is the address the owner gave this core for the outside, and `own` are those of this machine.
pub fn is_sealed(way: &Way, public: Option<&str>, own: &[IpAddr]) -> bool {
    if way.relayed.is_some_and(|part| part != "encrypted") {
        return false;
    }
    let from = way.from.to_canonical();
    // A carrier gives addresses of the same range as Tailscale does. Only Tailscale gives these, but not where IPv6 is off.
    let is_member = way.is_member
        || own.iter().any(|address| matches!(address, IpAddr::V6(address) if is_tailscale(address.segments())));
    let is_in_tailnet = |address: &IpAddr| match address {
        IpAddr::V4(address) => is_member && is_tailnet(*address),
        IpAddr::V6(address) => is_member && is_tailscale(address.segments()),
    };
    if is_in_tailnet(&from) {
        return true;
    }
    // The page of the app says nothing of the way: it came with the app.
    let over_https = way.page.is_some_and(|page| starts_with(page, "https://") && !page.ends_with("tauri.localhost"));
    let name = way.host.map(|host| name(host).to_ascii_lowercase()).unwrap_or_default();
    let address = name.parse::<IpAddr>().ok().map(|address| address.to_canonical());
    let public = public.filter(|url| starts_with(url, "https://")).map(|url| self::name(&url[8..]));
    let is_known = public.is_some_and(|public| name.eq_ignore_ascii_case(public))
        || address.is_some_and(|address| is_in_tailnet(&address) && own.contains(&address));
    if from.is_loopback() {
        return over_https || is_known;
    }
    // A proxy may dial this machine by one of its own addresses, which nobody else has. A link-local one others have.
    let is_here = own.contains(&from) && !matches!(from, IpAddr::V6(from) if from.is_unicast_link_local());
    // An address of this machine as the name shows nothing: whoever is near dials it as well, in plain.
    let is_plain = name == "localhost"
        || address.is_some_and(|address| address.is_loopback() || own.contains(&address) && !is_in_tailnet(&address));
    is_here && (over_https || is_known && !is_plain)
}

fn is_tailscale(segments: [u16; 8]) -> bool {
    segments[..3] == [0xfd7a, 0x115c, 0xa1e0]
}

fn starts_with(text: &str, start: &str) -> bool {
    text.get(..start.len()).is_some_and(|there| there.eq_ignore_ascii_case(start))
}

/// The name in `name:port`, without the brackets of an address.
fn name(host: &str) -> &str {
    let host = host.trim().trim_end_matches('/');
    let name = host.rsplit_once(':').filter(|(_, port)| !port.contains(']')).map_or(host, |(name, _)| name);
    name.trim_start_matches('[').trim_end_matches(']')
}

#[cfg(test)]
mod tests {
    use super::{Way, is_sealed};

    const PUBLIC: Option<&str> = Some("https://boite.example");
    const HOME: &[&str] = &["192.0.2.10", "2001:db8::10", "fe80::10"];
    const TAILNET: &[&str] = &["192.0.2.10", "100.64.0.15", "fd7a:115c:a1e0::15"];
    /// The same, with an adapter of Tailscale that has the one address.
    const NO_IPV6: &[&str] = &["192.0.2.10", "100.64.0.16"];

    fn sealed(
        from: &str,
        host: &str,
        page: Option<&str>,
        relayed: Option<&str>,
        public: Option<&str>,
        own: &[&str],
    ) -> bool {
        let is_member = own == NO_IPV6;
        let own: Vec<_> = own.iter().map(|address| address.parse().unwrap()).collect();
        is_sealed(&Way { from: from.parse().unwrap(), host: Some(host), page, relayed, is_member }, public, &own)
    }

    #[test]
    fn a_link_is_as_good_as_what_stands_before_it() {
        let https = Some("https://boite.example");
        for (is, from, host, page, relayed, public, own) in [
            // A tunnel of this machine, whose client nobody knows.
            (false, "127.0.0.1", "phone.example", Some("http://phone.example"), None, None, HOME),
            (true, "127.0.0.1", "phone.example", Some("https://phone.example"), None, None, HOME),
            (false, "127.0.0.1", "phone.example", Some("https://tauri.localhost"), None, None, HOME),
            (true, "127.0.0.1", "BOITE.example:443", None, Some("encrypted"), PUBLIC, HOME),
            (false, "127.0.0.1", "boite.example", None, Some("plain"), PUBLIC, HOME),
            (false, "127.0.0.1", "boite.example", None, None, Some("http://boite.example"), HOME),
            (true, "127.0.0.1", "100.64.0.15:3773", Some("http://tauri.localhost"), None, None, TAILNET),
            // The tailnet, which a carrier's range is not.
            (true, "100.101.102.103", "100.64.0.15:7000", None, None, None, TAILNET),
            (true, "::ffff:100.101.102.103", "100.64.0.15:7000", None, None, None, TAILNET),
            (true, "fd7a:115c:a1e0::1", "box.tail.ts.net", None, None, None, TAILNET),
            (false, "100.101.102.103", "100.64.0.15:7000", None, None, None, &["192.0.2.10", "100.64.0.15"]),
            (true, "100.101.102.103", "100.64.0.16:7000", None, None, None, NO_IPV6),
            (true, "127.0.0.1", "100.64.0.16:3773", None, None, None, NO_IPV6),
            (false, "192.0.2.20", "192.0.2.10:7000", None, None, None, NO_IPV6),
            (false, "100.101.102.103", "100.64.0.15:7000", None, Some("plain"), None, TAILNET),
            // The network at home.
            (false, "192.0.2.20", "192.0.2.10:7000", None, Some("encrypted"), None, HOME),
            (false, "192.0.2.20", "boite.example", https, None, PUBLIC, HOME),
            // A proxy that dials this machine by its own address.
            (true, "192.0.2.10", "boite.example", https, None, PUBLIC, HOME),
            (true, "192.0.2.10", "boite.example:443", Some("http://tauri.localhost"), None, PUBLIC, HOME),
            (true, "192.0.2.10", "192.0.2.10:8443", Some("https://192.0.2.10:8443"), None, None, HOME),
            (true, "192.0.2.10", "100.64.0.15:3773", None, None, None, TAILNET),
            (false, "192.0.2.10", "192.0.2.10:7000", None, None, None, HOME),
            (false, "192.0.2.10", "localhost:7000", Some("http://localhost:7000"), None, PUBLIC, HOME),
            (false, "192.0.2.10", "192.0.2.10:8080", None, None, Some("https://192.0.2.10"), HOME),
            (false, "192.0.2.10", "[::ffff:192.0.2.10]:8080", None, None, Some("https://[::ffff:192.0.2.10]"), HOME),
            (false, "fe80::10", "boite.example", https, None, PUBLIC, HOME),
        ] {
            assert_eq!(sealed(from, host, page, relayed, public, own), is, "{from} {host} {page:?} {relayed:?}");
        }
    }
}
