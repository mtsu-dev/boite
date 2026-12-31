//! Where a request comes from, and who makes it.

use super::{
    Body, Server,
    about::hostname,
    proxies::passed,
    relay,
    sealed::{Way, is_own, overheard},
};
use crate::{
    Caller,
    agent::door,
    devices::{self, Known},
    error::{Error, Result},
    group, plugins,
    settings::settings,
    token,
};
use api::core::{DeviceHello, Hello, Overheard};
use host::network::{self, Leads};
use hyper::{
    Response,
    header::{
        ACCESS_CONTROL_ALLOW_ORIGIN, AUTHORIZATION, CONTENT_TYPE, HOST, HeaderMap, HeaderName, HeaderValue, ORIGIN,
        VARY,
    },
};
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

    /// Who reads along on the way of a client, which is `near` when nothing shows that it is not on this machine.
    pub fn overheard(&self, headers: &HeaderMap, from: IpAddr, near: bool) -> Overheard {
        let page = text(headers, ORIGIN);
        if near && page.is_none_or(is_own) {
            return Overheard::Never;
        }
        let mut speaks_for = passed(headers);
        if speaks_for.is_empty() {
            speaks_for = text(headers, HeaderName::from_static("x-real-ip")).unwrap_or_default().into();
        }
        let public = self.app.read(|view| settings(view)).ok().and_then(|settings| settings.public_url);
        let way = Way {
            from,
            host: text(headers, HOST),
            page,
            passed: &speaks_for,
            relayed: text(headers, HeaderName::from_static(relay::LINK)),
            is_member: network::addresses().is_ok_and(|all| all.iter().any(|at| at.leads == Leads::Tailnet)),
        };
        overheard(&way, public.as_ref().map(|public| public.0.as_str()), &self.app.reach.own.lock())
    }

    /// Whether a page that opens a connection is ours: a browser says which site it is on. Programs say nothing.
    pub fn trusts(&self, headers: &HeaderMap) -> bool {
        let Some(origin) = headers.get(ORIGIN) else { return true };
        let Ok(origin) = origin.to_str() else { return false };
        self.serves(origin) || self.app.read(|view| Ok(group::trusts(view, origin))).unwrap_or_default()
    }

    /// A page of the owner on another address copies the pixels of a picture. Without one, the answer is another.
    pub fn readable(&self, headers: &HeaderMap, mut answer: Response<Body>) -> Response<Body> {
        let is_picture = |kind: &HeaderValue| kind.as_bytes().starts_with(b"image/");
        if answer.status().is_success() && answer.headers().get(CONTENT_TYPE).is_some_and(is_picture) {
            answer.headers_mut().append(VARY, HeaderValue::from_static("Origin"));
            if let Some(page) = headers.get(ORIGIN).filter(|_| self.trusts(headers)) {
                answer.headers_mut().insert(ACCESS_CONTROL_ALLOW_ORIGIN, page.clone());
            }
        }
        answer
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
            let agent = door::holder(view, key)?;
            Ok(agent.map(Caller::Agent).or(devices::holder(view, key)?).or_else(|| plugins::holder(self.app, key)))
        })
    }
}

/// Where else than from this machine a request really comes from. What Tailscale or another program passes on arrives
/// from here as well, but asks for another host, or says from whom in the last word of a header.
pub fn elsewhere(headers: &HeaderMap, from: IpAddr) -> Option<IpAddr> {
    let host = text(headers, HOST).unwrap_or_default();
    let is_passed = PASSED.iter().any(|name| headers.contains_key(*name));
    match from.to_canonical() {
        from if !from.is_loopback() => Some(from),
        _ if LOOPBACK.contains(&name_of(host)) && !is_passed => None,
        from => Some(passed(headers).rsplit(',').next().and_then(|last| last.trim().parse().ok()).unwrap_or(from)),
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
