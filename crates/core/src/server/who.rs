//! Where a request comes from, and who makes it.

use super::{Server, about::hostname, reach::is_tailnet, relay};
use crate::{
    Caller,
    devices::{self, Known},
    error::{Error, Result},
    group,
    settings::settings,
    token,
};
use api::core::{DeviceHello, Hello};
use hyper::header::{AUTHORIZATION, HOST, HeaderMap, HeaderName, ORIGIN};
use std::net::IpAddr;

/// What this machine calls itself.
pub(crate) const LOOPBACK: [&str; 3] = ["127.0.0.1", "localhost", "[::1]"];

/// What a program in front of the core says of whom it passes on.
const PASSED: [&str; 8] = [
    "forwarded",
    "x-forwarded-for",
    "x-forwarded-host",
    "x-forwarded-proto",
    "x-forwarded-port",
    "x-real-ip",
    "tailscale-funnel-request",
    relay::LINK,
];

impl Server {
    /// Takes the same time however much of the token is right.
    pub fn is_owner(&self, token: &str) -> bool {
        token.len() == self.token.len()
            && token.bytes().zip(self.token.bytes()).fold(0, |wrong, (a, b)| wrong | (a ^ b)) == 0
    }

    /// Where a request really comes from: `None` for this machine. What Tailscale or another program passes on
    /// arrives from here as well, but asks for another host, or says from whom in the last word of a header.
    pub fn origin(&self, headers: &HeaderMap, from: IpAddr) -> Option<IpAddr> {
        let host = text(headers, HOST).unwrap_or_default();
        let passed = text(headers, HeaderName::from_static("x-forwarded-for"));
        let is_passed = PASSED.iter().any(|name| headers.contains_key(*name));
        match from.to_canonical() {
            from if !from.is_loopback() => Some(from),
            _ if LOOPBACK.contains(&name_of(host)) && !is_passed => None,
            from => Some(passed.and_then(|passed| passed.rsplit(',').next()?.trim().parse().ok()).unwrap_or(from)),
        }
    }

    /// Whether nobody reads along on the way of a distant client.
    pub fn is_sealed(&self, headers: &HeaderMap, from: IpAddr) -> bool {
        let public = self.app.read(|view| settings(view)).ok().and_then(|settings| settings.public_url);
        let public = public.as_ref().and_then(|own| own.0.strip_prefix("https://")).map(name_of);
        let page = text(headers, ORIGIN).unwrap_or_default();
        let is_https = page.starts_with("https://") && !page.ends_with("tauri.localhost");
        let host = text(headers, HOST).map(|host| name_of(host).to_ascii_lowercase()).unwrap_or_default();
        is_private(from.to_canonical(), &host, is_https, public, &self.app.reach.own())
    }

    /// Whether a page that opens a connection is ours: a browser says which site it is on. Programs say nothing.
    pub fn trusts(&self, headers: &HeaderMap) -> bool {
        let Some(origin) = headers.get(ORIGIN) else { return true };
        let Ok(origin) = origin.to_str() else { return false };
        self.serves(origin) || self.app.read(|view| Ok(group::trusts(view, origin))).unwrap_or_default()
    }

    /// Whether a page of `origin` comes from this very machine or its app, as its owner has it.
    pub fn serves(&self, origin: &str) -> bool {
        if ["tauri://localhost", "http://tauri.localhost", "https://tauri.localhost"].contains(&origin) {
            return true;
        }
        let reach = &self.app.reach;
        let here = |name: &str| {
            LOOPBACK.contains(&name) || reach.has(name) || reach.is_open() && name.eq_ignore_ascii_case(&hostname())
        };
        let port = format!(":{}", self.info.endpoint.port);
        let name = origin.strip_prefix("http://").and_then(|site| site.strip_suffix(&port));
        name.is_some_and(here)
            || self.app.read(|view| settings(view)).is_ok_and(|settings| {
                settings.public_url.is_some_and(|own| own.0 == origin)
                    || settings.browser_origins.0.iter().any(|own| own.0 == origin)
            })
    }

    /// Where a page of this very machine was opened, if it is an address that others may reach.
    pub fn page(&self, headers: &HeaderMap) -> Option<String> {
        let page = text(headers, ORIGIN)?;
        let host = page.strip_prefix("https://").or_else(|| page.strip_prefix("http://"))?;
        (text(headers, HOST) == Some(host) && !LOOPBACK.contains(&name_of(host)) && self.serves(page))
            .then(|| page.into())
    }

    /// Who says hello, if they can prove it.
    pub fn whose(&self, hello: &Hello) -> Result<Known> {
        match (&hello.token, &hello.grant, &hello.ticket, &hello.device) {
            (None, Some(grant), None, _) => devices::admit(self.app, grant, hello),
            (None, None, None, Some(DeviceHello::Proof { id, at, nonce, sig })) => {
                group::sign_in(self.app, id, *at, nonce, sig, &hello.client)
            }
            (None, None, Some(ticket), _) => group::enter(self.app, ticket, &hello.client),
            (Some(token), None, None, _) => {
                let key = token::hash(token);
                match self.holder(&key)? {
                    Some(Caller::Paired(id, _)) => devices::came(self.app, id),
                    Some(caller) => Ok(Known::new(caller, key)),
                    None => Err(Error::Unauthorized("the token is wrong".into())),
                }
            }
            _ => {
                let one = "hello takes a token, a grant, a group ticket or a device signature";
                Err(Error::Unauthorized(one.into()))
            }
        }
    }

    /// Who is recognised by this [key](Known::key) at the moment.
    pub fn holder(&self, key: &str) -> Result<Option<Caller>> {
        if key == token::hash(&self.token) {
            return Ok(Some(Caller::Owner));
        }
        self.app.read(|view| {
            let agent = view.one("SELECT id FROM runs WHERE token = ?1", [key])?;
            Ok(agent.map(Caller::Agent).or(devices::holder(view, key)?))
        })
    }
}

/// Whether nobody but this machine reads what comes `from` an address, which asked for `host` from a page that may have
/// been served over HTTPS. `public` is the name this machine has out there, if that is over HTTPS.
///
/// The core has no TLS of its own. A tailnet has, between any two of its machines. Otherwise a program of this very
/// machine took the client in: it comes from the loopback, or from an address of ours, and what it was asked for says
/// how. An address of ours other than that of the tailnet is reached in plain, whoever passes it on.
fn is_private(from: IpAddr, host: &str, is_https: bool, public: Option<&str>, own: &[IpAddr]) -> bool {
    let tailnet = own.iter().find(|address| address.is_ipv4() && is_tailnet(**address));
    let is_named = tailnet.is_some_and(|address| address.to_string() == host) || public == Some(host);
    let host = host.trim_matches(['[', ']']);
    let is_plain = |address: &IpAddr| Some(address) != tailnet && address.to_string() == host;
    match from {
        from if from.is_loopback() => is_https || is_named,
        from if tailnet.is_some() && is_tailnet(from) => true,
        IpAddr::V6(from) if from.is_unicast_link_local() => false,
        from => own.contains(&from) && (is_https || is_named && !own.iter().any(is_plain)),
    }
}

pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    let (kind, token) = headers.get(AUTHORIZATION)?.to_str().ok()?.split_once(' ')?;
    kind.eq_ignore_ascii_case("bearer").then_some(token)
}

fn text(headers: &HeaderMap, name: HeaderName) -> Option<&str> {
    headers.get(name).and_then(|value| value.to_str().ok())
}

/// A host without its port.
fn name_of(host: &str) -> &str {
    host.rsplit_once(':').filter(|(_, port)| !port.contains(']')).map_or(host, |(name, _)| name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_way_is_private_when_it_is_over_https_or_a_tailnet() {
        let own = ["192.168.1.9", "100.70.0.1", "fe80::1"].map(|own| own.parse().unwrap());
        // From where, the host asked for, and whether the page was served over HTTPS.
        for (from, host, is_https, is) in [
            ("127.0.0.1", "box.tail.ts.net", true, true),
            ("127.0.0.1", "box.tail.ts.net", false, false),
            ("127.0.0.1", "boite.example", false, true),
            ("127.0.0.1", "100.70.0.1", false, true),
            ("127.0.0.1", "192.168.1.9", false, false),
            ("100.101.2.3", "100.70.0.1", false, true),
            ("fd7a:115c:a1e0::5", "100.70.0.1", false, true),
            ("192.168.1.20", "192.168.1.9", false, false),
            ("192.168.1.20", "boite.example", true, false),
            ("192.168.1.9", "boite.example", false, true),
            ("192.168.1.9", "192.168.1.9", false, false),
            ("192.168.1.9", "192.168.1.9", true, true),
            ("fe80::1", "boite.example", true, false),
        ] {
            let private = is_private(from.parse().unwrap(), host, is_https, Some("boite.example"), &own);
            assert_eq!(private, is, "{from} {host} {is_https}");
        }
        // Outside of a tailnet these addresses are those of a provider.
        let private = is_private("100.101.2.3".parse().unwrap(), "100.70.0.1", false, None, &own[..1]);
        assert!(!private);
    }
}
