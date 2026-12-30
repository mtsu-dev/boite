//! Whether somebody on the way can read what a distant client says.
//!
//! This core speaks plain HTTP. What hides a client is what stands before it: the tailnet, or a program of this
//! machine that took it in over HTTPS. Each shows in where the connection comes from and in what it asked for.

use super::reach::is_tailnet;
use api::core::Overheard;
use std::net::IpAddr;

/// How a client that is not on this machine came.
pub struct Way<'a> {
    pub from: IpAddr,
    /// The name it asked for, and the page that asked.
    pub host: Option<&'a str>,
    pub page: Option<&'a str>,
    /// For whom a program in front of this core says it speaks, one address after the other.
    pub passed: &'a str,
    /// What the machine of the group that carries it says of its own part of the way.
    pub relayed: Option<&'a str>,
    /// Whether this machine has an adapter of Tailscale.
    pub is_member: bool,
}

/// `public` is the address the owner gave this core for the outside, and `own` are those of this machine.
pub fn overheard(way: &Way, public: Option<&str>, own: &[IpAddr]) -> Overheard {
    let here = match () {
        () if is_sealed(way, public, own) => Overheard::Never,
        () if is_near(way) => Overheard::Nearby,
        () => Overheard::Anywhere,
    };
    way.relayed.map_or(here, |part| here.max(part.into()))
}

/// Whether what is said in plain stays in a private network. The name has to be of one as well: a container hears its
/// visitors from the internet by an address of the machine it is on. So have the page and those a proxy speaks for: it
/// may ask for this core by a name of its own.
fn is_near(way: &Way) -> bool {
    let is_theirs = |host: &str| {
        let name = name(host).to_ascii_lowercase();
        name.parse().map_or_else(|_| is_local(&name), is_private)
    };
    let stays = || {
        let mut passed = way.passed.split(',').map(str::trim).filter(|one| !one.is_empty());
        way.host.is_some_and(is_theirs)
            && way.page.filter(|page| starts_with(page, "http://")).is_none_or(|page| is_theirs(&page[7..]))
            && passed.all(|one| one.split('%').next().is_some_and(|one| one.parse().is_ok_and(is_private)))
    };
    is_private(way.from) && (over_https(way) || stays())
}

/// What is given out within a home, an office or a tailnet, and leads nowhere outside of it.
fn is_private(address: IpAddr) -> bool {
    match address.to_canonical() {
        IpAddr::V4(it) => it.is_private() || it.is_link_local() || it.is_loopback() || is_tailnet(it),
        IpAddr::V6(it) => it.is_unique_local() || it.is_unicast_link_local() || it.is_loopback(),
    }
}

/// Whether the outside knows no such name: one of a machine alone, or one that a box at home or a tailnet gives.
fn is_local(name: &str) -> bool {
    let ends = [".local", ".lan", ".home", ".internal", ".localdomain", ".localhost", ".home.arpa", ".ts.net"];
    !name.is_empty() && !name.contains(['.', ':']) || ends.iter().any(|end| name.ends_with(end))
}

/// Whether a page tells of nobody but this machine: one it gave to itself, or the app's. A proxy may ask for this core by
/// a loopback name, and say nothing of itself.
pub fn is_own(page: &str) -> bool {
    let name = if starts_with(page, "http://") { name(&page[7..]) } else { return true };
    ["localhost", "tauri.localhost"].iter().any(|own| name.eq_ignore_ascii_case(own))
        || name.parse::<IpAddr>().is_ok_and(|address| address.to_canonical().is_loopback())
}

/// The page of the app says nothing of the way: it came with the app.
fn over_https(way: &Way) -> bool {
    way.page.is_some_and(|page| starts_with(page, "https://") && !page.ends_with("tauri.localhost"))
}

/// Whether nobody at all reads along on the part of the way that ends here.
fn is_sealed(way: &Way, public: Option<&str>, own: &[IpAddr]) -> bool {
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
    let name = way.host.map(|host| name(host).to_ascii_lowercase()).unwrap_or_default();
    let address = name.parse::<IpAddr>().ok().map(|address| address.to_canonical());
    let public = public.filter(|url| starts_with(url, "https://")).map(|url| self::name(&url[8..]));
    let is_ours = |address: IpAddr| is_in_tailnet(&address) && own.contains(&address);
    // Whoever opened a page in plain came by its name, whatever name a proxy hands on.
    let hides = way.page.is_none_or(|page| {
        is_own(page) || self::name(&page[7..]).parse::<IpAddr>().is_ok_and(|address| is_ours(address.to_canonical()))
    });
    let is_known =
        hides && (public.is_some_and(|public| name.eq_ignore_ascii_case(public)) || address.is_some_and(is_ours));
    let is_loopback = name == "localhost" || address.is_some_and(|address| address.is_loopback());
    if from.is_loopback() {
        // Another machine of the group may run beside this one, and says how its own part of the way is. A proxy says for
        // whom it speaks.
        return over_https(way) || is_known || is_loopback && way.relayed.is_some() && way.passed.is_empty();
    }
    // A proxy may dial this machine by one of its own addresses, which nobody else has. A link-local one others have.
    let is_here = own.contains(&from) && !matches!(from, IpAddr::V6(from) if from.is_unicast_link_local());
    // An address of this machine as the name shows nothing: whoever is near dials it as well, in plain.
    let is_plain = is_loopback || address.is_some_and(|address| own.contains(&address) && !is_in_tailnet(&address));
    is_here && (over_https(way) || is_known && !is_plain)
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
    use super::{Way, is_own, overheard};
    use api::core::Overheard::{self, Anywhere, Nearby, Never};

    const PUBLIC: Option<&str> = Some("https://boite.example");
    const HOME: &[&str] = &["192.0.2.10", "2001:db8::10", "fe80::10"];
    const TAILNET: &[&str] = &["192.0.2.10", "100.64.0.15", "fd7a:115c:a1e0::15"];
    /// The same, with an adapter of Tailscale that has the one address.
    const NO_IPV6: &[&str] = &["192.0.2.10", "100.64.0.16"];

    fn heard(
        from: &str,
        host: &str,
        page: Option<&str>,
        relayed: Option<&str>,
        public: Option<&str>,
        own: &[&str],
    ) -> Overheard {
        let is_member = own == NO_IPV6;
        let own: Vec<_> = own.iter().map(|address| address.parse().unwrap()).collect();
        let way = Way { from: from.parse().unwrap(), host: Some(host), page, passed: "", relayed, is_member };
        overheard(&way, public, &own)
    }

    #[test]
    fn a_link_is_as_good_as_what_stands_before_it() {
        let https = Some("https://boite.example");
        for (is, from, host, page, relayed, public, own) in [
            // A tunnel of this machine, whose client nobody knows.
            (Anywhere, "127.0.0.1", "phone.example", Some("http://phone.example"), None, None, HOME),
            (Never, "127.0.0.1", "phone.example", Some("https://phone.example"), None, None, HOME),
            (Anywhere, "127.0.0.1", "phone.example", Some("https://tauri.localhost"), None, None, HOME),
            (Never, "127.0.0.1", "BOITE.example:443", None, Some("encrypted"), PUBLIC, HOME),
            (Anywhere, "127.0.0.1", "boite.example", None, Some("plain"), PUBLIC, HOME),
            (Anywhere, "127.0.0.1", "boite.example", None, None, Some("http://boite.example"), HOME),
            (Never, "127.0.0.1", "100.64.0.15:3773", Some("http://tauri.localhost"), None, None, TAILNET),
            // A proxy that also serves the public name in plain hands it on as it is.
            (Anywhere, "127.0.0.1", "boite.example", Some("http://boite.example"), None, PUBLIC, HOME),
            (Anywhere, "192.0.2.10", "boite.example", Some("http://boite.example"), None, PUBLIC, HOME),
            (Anywhere, "127.0.0.1", "100.64.0.15:3773", Some("http://boite.example"), None, PUBLIC, TAILNET),
            (Never, "127.0.0.1", "100.64.0.15:3773", Some("http://100.64.0.15:3773"), None, None, TAILNET),
            // The tailnet. A carrier's range may be one, which nobody here can tell.
            (Never, "100.101.102.103", "100.64.0.15:7000", None, None, None, TAILNET),
            (Never, "::ffff:100.101.102.103", "100.64.0.15:7000", None, None, None, TAILNET),
            (Never, "fd7a:115c:a1e0::1", "box.tail.ts.net", None, None, None, TAILNET),
            (Nearby, "100.101.102.103", "100.64.0.15:7000", None, None, None, &["192.0.2.10", "100.64.0.15"]),
            (Never, "100.101.102.103", "100.64.0.16:7000", None, None, None, NO_IPV6),
            (Never, "127.0.0.1", "100.64.0.16:3773", None, None, None, NO_IPV6),
            (Anywhere, "192.0.2.20", "192.0.2.10:7000", None, None, None, NO_IPV6),
            (Anywhere, "100.101.102.103", "100.64.0.15:7000", None, Some("plain"), None, TAILNET),
            // The network at home.
            (Anywhere, "192.0.2.20", "192.0.2.10:7000", None, Some("encrypted"), None, HOME),
            (Anywhere, "192.0.2.20", "boite.example", https, None, PUBLIC, HOME),
            // A proxy that dials this machine by its own address.
            (Never, "192.0.2.10", "boite.example", https, None, PUBLIC, HOME),
            (Never, "192.0.2.10", "boite.example:443", Some("http://tauri.localhost"), None, PUBLIC, HOME),
            (Never, "192.0.2.10", "192.0.2.10:8443", Some("https://192.0.2.10:8443"), None, None, HOME),
            (Never, "192.0.2.10", "100.64.0.15:3773", None, None, None, TAILNET),
            (Anywhere, "192.0.2.10", "192.0.2.10:7000", None, None, None, HOME),
            (Anywhere, "192.0.2.10", "localhost:7000", Some("http://localhost:7000"), None, PUBLIC, HOME),
            (Anywhere, "192.0.2.10", "192.0.2.10:8080", None, None, Some("https://192.0.2.10"), HOME),
            (Anywhere, "192.0.2.10", "[::ffff:192.0.2.10]:8080", None, None, Some("https://[::ffff:192.0.2.10]"), HOME),
            // A link-local address may be one of another link, whose page was over HTTPS.
            (Nearby, "fe80::10", "boite.example", https, None, PUBLIC, HOME),
            // A private network, by its addresses and by the names it gives.
            (Nearby, "192.168.1.20", "192.168.1.60:3773", None, None, None, HOME),
            (Nearby, "::ffff:10.0.0.4", "10.0.0.2:3773", None, Some("encrypted"), None, HOME),
            (Nearby, "192.168.1.20", "nas:3773", None, None, None, HOME),
            (Nearby, "192.168.1.20", "NAS.local:3773", None, None, None, HOME),
            (Nearby, "192.168.1.20", "nas.home.arpa", None, None, None, HOME),
            (Nearby, "fd12:3456::4", "[fd12:3456::10]:3773", None, None, None, HOME),
            (Nearby, "127.0.0.1", "192.168.1.60:3773", None, None, None, HOME),
            (Anywhere, "203.0.113.4", "192.168.1.60:3773", None, None, None, HOME),
            (Anywhere, "172.32.0.1", "192.168.1.60:3773", None, None, None, HOME),
            (Anywhere, "192.168.1.20", "10.boite.example", None, None, None, HOME),
            (Anywhere, "192.168.1.20", "", None, None, None, HOME),
            // A container, whose gateway stands for every client, and a proxy in another one.
            (Nearby, "172.17.0.1", "192.168.1.60:3773", None, None, None, HOME),
            (Nearby, "172.17.0.1", "box.tail.ts.net:3773", None, None, None, HOME),
            (Anywhere, "172.17.0.1", "203.0.113.9:3773", None, None, None, HOME),
            (Anywhere, "172.17.0.1", "boite.example", None, None, PUBLIC, HOME),
            (Nearby, "172.18.0.3", "boite.example", https, None, PUBLIC, HOME),
            // Another machine took it in: the worse part of the way counts.
            (Never, "127.0.0.1", "127.0.0.1:3773", None, Some("encrypted"), None, HOME),
            (Nearby, "127.0.0.1", "127.0.0.1:3773", None, Some("private"), None, HOME),
            (Nearby, "100.101.102.103", "100.64.0.15:7000", None, Some("private"), None, TAILNET),
            (Anywhere, "192.168.1.20", "192.168.1.60:3773", None, Some("plain"), None, HOME),
        ] {
            assert_eq!(heard(from, host, page, relayed, public, own), is, "{from} {host} {page:?} {relayed:?}");
        }
    }

    #[test]
    fn a_proxy_that_asks_by_a_loopback_name_hides_nobody() {
        for (is, page, relayed, passed) in [
            (Never, None, Some("encrypted"), ""),
            (Anywhere, None, Some("encrypted"), "203.0.113.4"),
            (Nearby, None, Some("encrypted"), "192.168.1.20"),
            (Nearby, None, None, "fe80::4%3"),
            (Nearby, Some("http://nas:3773"), None, ""),
            (Anywhere, Some("http://boite.example"), None, ""),
        ] {
            let from = "127.0.0.1".parse().unwrap();
            let way = Way { from, host: Some("127.0.0.1:3773"), page, passed, relayed, is_member: false };
            assert_eq!(overheard(&way, None, &[]), is, "{page:?} {relayed:?} {passed:?}");
        }
        for (is, page) in [
            (true, "http://localhost:5173"),
            (true, "http://[::1]:3773"),
            (true, "http://tauri.localhost"),
            (true, "https://boite.example"),
            (false, "http://nas:3773"),
            (false, "http://boite.example"),
        ] {
            assert_eq!(is_own(page), is, "{page}");
        }
    }

    #[test]
    fn a_proxy_with_a_name_of_its_own_for_the_core_hides_nobody() {
        for (is, page, passed) in [
            (Nearby, None, ""),
            (Nearby, Some("http://nas:3773"), "192.168.1.20"),
            (Nearby, Some("http://tauri.localhost"), "fd12:3456::4, 172.18.0.2"),
            (Nearby, Some("https://boite.example"), "203.0.113.4"),
            (Anywhere, Some("http://boite.example"), ""),
            (Anywhere, Some("http://tauri.localhost"), "203.0.113.4, 172.18.0.2"),
            (Anywhere, None, "2001:db8::4"),
            (Anywhere, None, "unknown"),
        ] {
            let from = "172.18.0.3".parse().unwrap();
            let way = Way { from, host: Some("core:3773"), page, passed, relayed: None, is_member: false };
            assert_eq!(overheard(&way, None, &[]), is, "{page:?} {passed:?}");
        }
    }
}
