//! The link that somebody comes in with: `boite://contact#`, then who invites and where they answer. Its token is good
//! once, for a day, and only what it hashes to is kept.

use super::{Card, Known, MOST, card, check, funnel, lan, list, shares, state::own_since};
use crate::{
    App,
    devices::tailscale,
    error::{Error, Result, refuse},
    keys,
    router::Ctx,
    store::{Db, Tx},
    timers::{self, Timer},
    token,
};
use api::{
    Time,
    contacts::{Cancelled, Invitation, InviteParams, Role, Share, Updated, Via},
};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD as BASE64};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, net::IpAddr, time::Duration};
use tokio::net::lookup_host;
use url::{Host, Url};

const PREFIX: &str = "boite://contact#";
pub const DOCUMENT: &str = "contacts:invites";
/// How many invitations are open at most.
const OPEN: usize = 16;
const GOOD_FOR: Duration = Duration::from_secs(24 * 60 * 60);
const LONGEST: usize = 8192;
const PLAIN: &str = "expected https, or http to a tailnet name or address, or numeric loopback";

/// What a link says, in the order that every version writes it.
#[derive(Serialize)]
struct Written<'a> {
    v: u8,
    c: &'a str,
    k: &'a str,
    x: &'a str,
    m: &'a str,
    u: &'a str,
    t: &'a str,
    s: Option<&'a str>,
    e: Time,
    #[serde(skip_serializing_if = "Option::is_none")]
    n: Option<&'a str>,
}

/// The same, read.
pub struct Invite {
    pub card: Card,
    pub url: String,
    pub token: String,
    /// Where Tailscale lets this machine reach the other one.
    pub share: Option<String>,
    /// It leads into a local network.
    pub lan: bool,
}

/// An invitation that somebody may still come in with, by the hash of its token.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Open {
    expires_at: Time,
    #[serde(default, skip_serializing_if = "api::is_false")]
    pub lan: bool,
}

fn wrong(field: &str, why: &str) -> Error {
    Error::Invalid(format!("{field}: {why}"))
}

pub async fn make(Ctx { app, .. }: Ctx, InviteParams { share, internet, lan }: InviteParams) -> Result<Invitation> {
    if lan && internet {
        return Err(wrong("lan", "expected false with internet; an invitation reaches one network"));
    }
    app.read(|view| has_room(view, Time::now()))?;
    if internet {
        let turn = funnel::turn(app).await;
        let made = match funnel::open(app).await {
            Ok(url) => written(app, &url, Share::None, Via::Internet).inspect(|_| funnel::watch(app, url)),
            Err(error) => Err(error),
        };
        drop(turn);
        // What was opened for an invitation that came to nothing is closed again.
        if made.is_err() {
            funnel::settle(app);
        }
        return made;
    }
    if lan {
        let (url, _hold) = lan::open(app).await?;
        return written(app, &url, Share::None, Via::Lan);
    }
    // Not what was heard a minute ago: whoever invites again may have just connected Tailscale.
    let (own, share) = (own_since(app, Duration::ZERO).await, share.unwrap_or(true));
    let url = own_url(app, &own, share)?;
    let share = if share { shares::share(app, own.address).await } else { Share::None };
    written(app, &url, share, Via::Tailnet)
}

/// Writes an invitation down, and the link that shows it.
fn written(app: &'static App, url: &str, share: Share, via: Via) -> Result<Invitation> {
    let lan = via == Via::Lan;
    app.write(|tx| {
        // Another one may have been made meanwhile, or contacts turned off.
        has_room(tx, tx.now)?;
        // The other side knows a secret by its 64 digits.
        let (secret, expires_at, own) = (token::hash(token::new()), tx.now + GOOD_FOR, card(tx, tx.app)?);
        let mut open = open(tx, tx.now)?;
        open.insert(token::hash(&secret), Open { expires_at, lan });
        keep(tx, &open)?;
        let s = if let Share::Created { url } = &share { Some(url.as_str()) } else { None };
        let (c, k, x, m, t) = (&own.core_id, &own.public_key, &own.sealed, &own.machine, &secret);
        // An older Boite refuses the second version rather than call an address of a local network.
        let (v, n) = if lan { (2, Some("lan")) } else { (1, None) };
        let written = serde_json::to_vec(&Written { v, c, k, x, m, u: url, t, s, e: expires_at, n })?;
        let link = format!("{PREFIX}{}", BASE64.encode(written));
        Ok(Invitation { link, expires_at, share, via })
    })
}

fn has_room(db: &Db, now: Time) -> Result<()> {
    check(db)?;
    if list(db)?.len() >= MOST {
        refuse!("at most {MOST} contacts; remove one first");
    }
    if open(db, now)?.len() >= OPEN {
        refuse!("at most {OPEN} open invitations; cancel them or wait for one to be used or to expire");
    }
    Ok(())
}

/// Where somebody finds this machine in its tailnet, or in theirs once it is shared.
pub fn own_url(app: &App, own: &tailscale::Own, share: bool) -> Result<String> {
    let Some(name) = &own.name else {
        let why = match own.address {
            Some(_) => tailscale::NAMELESS,
            None => "this machine is not on a tailnet; connect it to Tailscale, then invite again",
        };
        return Err(Error::Unavailable(format!("contacts.invite: {why}")));
    };
    // No other server of tailnets has one machine in two of them.
    if share && !name.ends_with(".ts.net") {
        return Err(Error::Unavailable(format!(
            "contacts.invite: {name} is on a tailnet that cannot share a machine with another one (Headscale); for \
             someone on another network, ask them to invite you, or add them to your tailnet and invite them as \
             already on it"
        )));
    }
    Ok(app.url.replace("127.0.0.1", name))
}

pub fn cancel(tx: &mut Tx) -> Result<Cancelled> {
    let cancelled = open(tx, tx.now)?.len();
    keep(tx, &BTreeMap::new())?;
    Ok(Cancelled { cancelled })
}

/// Those that are still good.
pub fn open(db: &Db, now: Time) -> Result<BTreeMap<String, Open>> {
    let mut all: BTreeMap<String, Open> = db.document(DOCUMENT)?;
    all.retain(|_, open| open.expires_at > now);
    Ok(all)
}

/// Spends one, if it is open.
pub fn spend(tx: &mut Tx, hash: &str) -> Result<Option<Open>> {
    let mut all = open(tx, tx.now)?;
    let spent = all.remove(hash);
    if spent.is_some() {
        keep(tx, &all)?;
    }
    Ok(spent)
}

pub fn keep(tx: &mut Tx, open: &BTreeMap<String, Open>) -> Result<()> {
    tx.put_document(DOCUMENT, open)?;
    match open.values().map(|open| open.expires_at).min() {
        Some(at) => timers::set(tx, &Timer::Invitations, at)?,
        None => timers::unset(tx, &Timer::Invitations)?,
    }
    tx.emit(&Updated {});
    // This machine is open to its tailnet, or to its network, for as long as somebody may come.
    tx.then(|app| app.reach.asked.notify_one());
    tx.then(funnel::settle);
    Ok(())
}

/// One may have expired.
pub fn due(tx: &mut Tx) -> Result<()> {
    let left = open(tx, tx.now)?;
    if left.len() < tx.document::<BTreeMap<String, Open>>(DOCUMENT)?.len() { keep(tx, &left) } else { Ok(()) }
}

/// Whether somebody may call this machine by its name in the tailnet.
pub fn is_awaited(db: &Db, now: Time) -> Result<bool> {
    Ok(super::is_on(db) && is_needed(db, now)?)
}

/// The same, whether or not contacts are on just now.
pub fn is_needed(db: &Db, now: Time) -> Result<bool> {
    let calls = |known: &Known| known.role == Role::Host && !known.lan;
    Ok(list(db)?.iter().any(calls) || open(db, now)?.values().any(|open| !open.lan))
}

/// What a link says, if all of it makes sense and it is not too late.
pub fn read(link: &str, now: Time) -> Result<Invite> {
    let text = link.trim().strip_prefix(PREFIX).filter(|_| link.len() <= LONGEST);
    let text = text.ok_or_else(|| wrong("link", &format!("expected an invitation starting with {PREFIX}")))?;
    let said = BASE64.decode(text).ok().and_then(|said| serde_json::from_slice::<Value>(&said).ok());
    let said = said.filter(Value::is_object);
    let said = said.ok_or_else(|| wrong("link", "expected base64url JSON after the prefix"))?;
    let word = |name: &str| said[name].as_str().unwrap_or_default();
    let lan = match said["v"].as_u64() {
        Some(1) if said["n"].is_null() => false,
        Some(2) if said["n"] == "lan" => true,
        Some(1 | 2) => return Err(wrong("link.n", "expected 'lan' in a version 2 invitation only")),
        _ => return Err(wrong("link.v", "expected 1 or 2; this invitation needs a newer Boite")),
    };
    let card = Card {
        core_id: word("c").into(),
        public_key: word("k").into(),
        sealed: word("x").into(),
        machine: word("m").into(),
    };
    let card = checked(card, "link")?;
    if !is_token(word("t")) {
        return Err(wrong("link.token", "expected 64 hex characters"));
    }
    let Some(expires_at) = said["e"].as_i64() else {
        return Err(wrong("link.expiresAt", "expected a timestamp"));
    };
    if expires_at <= now.0 {
        return Err(wrong("link", "this invitation expired; ask for a new one"));
    }
    let share = Some(&said["s"]).filter(|share| !share.is_null());
    if share.is_some_and(|share| !share.as_str().is_some_and(is_share)) {
        return Err(wrong("link.share", "expected a https://login.tailscale.com share link or null"));
    }
    if lan && share.is_some() {
        return Err(wrong("link.share", "expected null in a local network invitation"));
    }
    let share = share.and_then(Value::as_str).map(str::to_string);
    let url = if lan { lan::origin(word("u"), "link.url") } else { origin(word("u"), "link.url") }?;
    Ok(Invite { card, url, token: word("t").into(), share, lan })
}

pub fn is_token(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|letter| matches!(letter, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_share(link: &str) -> bool {
    let path = link.strip_prefix("https://login.tailscale.com/").unwrap_or_default();
    let plain = |letter: u8| letter.is_ascii_alphanumeric() || b"/_-.?=&".contains(&letter);
    (1..=500).contains(&path.len()) && path.bytes().all(plain)
}

/// What the other side says of itself, if its name is that of its key.
pub fn checked(card: Card, field: &str) -> Result<Card> {
    let Some(id) = keys::name_of(&card.public_key) else {
        return Err(wrong(&format!("{field}.publicKey"), "expected an Ed25519 public key in PEM"));
    };
    if id != card.core_id {
        return Err(wrong(&format!("{field}.coreId"), "expected the SHA-256 of its public key"));
    }
    if !BASE64.decode(&card.sealed).is_ok_and(|key| key.len() == 32) {
        return Err(wrong(&format!("{field}.box"), "expected an X25519 public key"));
    }
    Ok(Card { machine: machine(&card.machine, &format!("{field}.machine"))?, ..card })
}

pub fn machine(name: &str, field: &str) -> Result<String> {
    if name.trim().is_empty() || name.encode_utf16().count() > 100 {
        return Err(wrong(field, "expected 1 to 100 characters"));
    }
    Ok(name.trim().into())
}

/// Where a contact is called: by HTTPS anywhere, and in the clear only where the tailnet is what carries it.
pub fn origin(text: &str, field: &str) -> Result<String> {
    let url = Url::parse(text).ok().filter(|url| text.len() <= 2048 && url.has_host());
    let url = url.ok_or_else(|| wrong(field, "expected an http or https origin"))?;
    let is_bare = url.path() == "/" && url.query().is_none() && url.fragment().is_none();
    if !is_bare || !url.username().is_empty() || url.password().is_some() {
        return Err(wrong(field, "expected an origin without credentials, path, query or fragment"));
    }
    let is_carried = match url.host() {
        Some(Host::Domain(_)) => true,
        Some(Host::Ipv4(at)) => is_carried(at.into()),
        Some(Host::Ipv6(at)) => is_carried(at.into()),
        None => false,
    };
    if url.scheme() == "https" || url.scheme() == "http" && is_carried {
        return Ok(url.origin().ascii_serialization());
    }
    Err(wrong(field, PLAIN))
}

/// Whether what goes there in the clear is read by nobody else: this machine, or one of a tailnet.
fn is_carried(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(at) => at == std::net::Ipv4Addr::LOCALHOST || matches!(at.octets(), [100, 64..=127, ..]),
        IpAddr::V6(at) => at == std::net::Ipv6Addr::LOCALHOST || matches!(at.segments(), [0xfd7a, 0x115c, 0xa1e0, ..]),
    }
}

/// A name of nobody's knowledge has to lead into the tailnet each time it is called. One of `ts.net` is not looked
/// up: that of a shared machine may lead nowhere until the share is accepted.
pub async fn check_name(origin: &str, field: &str) -> Result<()> {
    let url = Url::parse(origin)?;
    let Some(Host::Domain(host)) = url.host().filter(|_| url.scheme() == "http") else { return Ok(()) };
    if host.ends_with(".ts.net") {
        return Ok(());
    }
    let Ok(found) = lookup_host((host, 0)).await else {
        return Err(Error::Unavailable(format!(
            "{field}: {host} does not resolve, so this machine is not on the inviter's tailnet; join that tailnet with \
             MagicDNS on, or ask the inviter for an invitation for another network"
        )));
    };
    let found: Vec<IpAddr> = found.map(|at| at.ip()).collect();
    if found.is_empty() || !found.iter().all(|at| is_carried(*at)) {
        let found: Vec<_> = found.iter().map(ToString::to_string).collect();
        let found = if found.is_empty() { "nothing".into() } else { found.join(", ") };
        return Err(wrong(field, &format!("{host} resolves to {found}, outside the tailnet; {PLAIN}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_contact_is_called_where_nobody_listens() {
        for good in [
            "https://desk.example.com",
            "http://desk.tail1234.ts.net:7347",
            "http://desk",
            "http://100.64.0.7:7347",
            "http://127.0.0.1:7347",
            "http://[fd7a:115c:a1e0::7]:7347",
        ] {
            assert_eq!(origin(good, "url").unwrap(), good);
        }
        for bad in [
            "",
            "ftp://desk",
            "http://192.168.1.4:7347",
            "http://203.0.113.4",
            "http://desk/a",
            "http://desk?a",
            "http://me@desk",
            "http://100.128.0.1",
            "http://[2001:db8::1]",
        ] {
            assert!(origin(bad, "url").is_err(), "{bad}");
        }
    }

    #[test]
    fn a_share_is_a_link_of_tailscale() {
        assert!(is_share("https://login.tailscale.com/admin/invite/abc_1-2"));
        for bad in
            ["https://login.tailscale.com/", "https://login.tailscale.com.example/a", "http://login.tailscale.com/a"]
        {
            assert!(!is_share(bad), "{bad}");
        }
    }
}
