//! The machines that are linked to this one by hand, without a group: their agents and those of this one write to each
//! other, and read each other where the owner allows it. An app that is connected to two machines links them by itself.
//!
//! A link is the public key of the other machine, which each of the two was given. What they say is signed with it and
//! goes to one address, or through the app of the owner that [carries](super::bridge) it. A machine that comes into the
//! group needs its link no longer.
//!
//! Whoever lets agents speak with other machines asks here for them: [`machine`], [`machines`] and [`may_read`] know
//! those of the group and those that are linked.

use super::{
    Member, ask,
    ask::Operation,
    bridge, card, member, others, own_name,
    readers::{self, allow},
    roster,
    roster::Roster,
    visits,
};
use crate::{
    App, contacts,
    error::{Error, Result, log, refuse},
    import::{Kind, Since},
    keys,
    router::Routes,
    settings::settings,
    store::{Db, Tx},
    talk::mail,
    words,
};
use api::{
    DONE, Done, Empty,
    group::MachineParams,
    talk::{Check, Identity, Peer, Peers, Trust, TrustParams, Untrust},
};
use url::{Host, Url};

const DOCUMENT: &str = "group.links";
/// How many machines are linked at most.
const MOST: usize = 32;
/// All that a linked machine may ask for. The rest is between the machines of a group.
const OPERATIONS: [&str; 6] =
    [ask::Directory::NAME, ask::Deliver::NAME, ask::Stands::NAME, ask::Stood::NAME, ask::Search::NAME, ask::Read::NAME];

pub fn routes(routes: &mut Routes) {
    routes.read::<Identity>(|view, _| {
        let card = card(view, view.app)?;
        // The address of a link made by hand: a machine takes none in clear text but of its own loopback.
        let url = settings(view)?.public_url.map_or_else(|| view.app.url.clone(), |own| own.0);
        let (core_id, name, public_key) = (card.core_id, card.name, card.public_key);
        Ok(Peer { core_id, name, url, public_key, read_threads: None, via_client: None })
    });
    routes.read::<Peers>(|view, _| list(view));
    routes.write::<Trust>(|tx, TrustParams { peer }| trust(tx, peer));
    routes.write::<Untrust>(|tx, MachineParams { core_id }| untrust(tx, &core_id));
    routes.call::<Check, _>(|ctx, MachineParams { core_id }| check(ctx.app, core_id));
    bridge::routes(routes);
}

pub fn list(db: &Db) -> Result<Vec<Peer>> {
    db.document(DOCUMENT)
}

pub fn find(db: &Db, id: &str) -> Result<Option<Peer>> {
    Ok(list(db)?.into_iter().find(|link| link.core_id == id))
}

/// Another machine whose agents write to those of this one.
pub fn machine(db: &Db, id: &str) -> Result<Member> {
    if let Ok(member) = member(db, id) {
        return Ok(member);
    }
    let link = find(db, id)?.map(Member::linked);
    link.ok_or_else(|| Error::Refused("destination machine is not trusted for coordination".into()))
}

pub fn machines(db: &Db, app: &App) -> Result<Vec<Member>> {
    let mut all = others(db, app)?;
    for link in list(db)? {
        if !all.iter().any(|known| known.card.core_id == link.core_id) {
            all.push(Member::linked(link));
        }
    }
    Ok(all)
}

/// Whether the agents of another machine read the conversations of this one.
pub fn may_read(db: &Db, app: &App, id: &str) -> Result<bool> {
    match find(db, id)? {
        Some(link) => Ok(link.read_threads == Some(true)),
        None => readers::may_read(db, app, id),
    }
}

/// Refuses what only a machine of the group may ask for.
pub fn check_operation(operation: &str) -> Result<()> {
    let what = match operation {
        known if OPERATIONS.contains(&known) => return Ok(()),
        "thread.start" => "starts threads here",
        "thread.move" => "moves threads here",
        _ if operation.starts_with("delegation.") => "reads its models or runs subagents here",
        _ if operation.starts_with("setting.") => "reads or announces its settings",
        _ if operation.starts_with("relay.") || operation.starts_with("contact.") => "relays for a contact",
        _ if operation.starts_with("bot.") => "looks after projects here",
        _ => {
            let known = "operation: expected directory, deliver, receipt, search, read, group.sync or group.push";
            return Err(Error::Invalid(known.into()));
        }
    };
    refuse!("operation: only a machine of this core's group {what}");
}

fn trust(tx: &mut Tx, asked: Peer) -> Result<Peer> {
    let wrong = |field: &str, expected: &str| Error::Invalid(format!("peer.{field}: {expected}"));
    let id = asked.core_id.clone();
    let named = keys::name_of(&asked.public_key).ok_or_else(|| wrong("publicKey", "expected Ed25519"))?;
    if named != id || id == tx.app.keys.id {
        return Err(wrong("coreId", "expected the other machine public key fingerprint"));
    }
    if contacts::is_close(tx, &id)? {
        refuse!("peer.coreId: that core is a contact; contacts are linked in Contacts");
    }
    let name = words::text("peer.name", &asked.name, 100, true)?;
    let url = origin(&asked.url).map_err(|expected| wrong("url", expected))?;
    if member(tx, &id).is_ok() {
        allow(tx, &id, asked.read_threads)?;
        let read_threads = Some(readers::may_read(tx, tx.app, &id)?);
        return Ok(Peer { name, url, read_threads, via_client: Some(asked.via_client == Some(true)), ..asked });
    }
    let mut links = list(tx)?;
    let before = links.iter().position(|link| link.core_id == id).map(|at| links.remove(at));
    if links.len() >= MOST {
        refuse!("at most {MOST} coordination peers");
    }
    let (reads, carried) = before.map_or((None, None), |link| (link.read_threads, link.via_client));
    let link = Peer {
        name,
        url,
        read_threads: Some(asked.read_threads.or(reads) == Some(true)),
        via_client: Some(asked.via_client.or(carried) == Some(true)),
        ..asked
    };
    links.push(link.clone());
    tx.put_document(DOCUMENT, &links)?;
    // What waits for it may have waited for this address.
    visits::call(tx, &id)?;
    Ok(link)
}

/// By HTTPS from one machine to another, and in the clear only on this one.
fn origin(text: &str) -> Result<String, &'static str> {
    let url = Url::parse(text).ok().filter(|url| text.len() <= 2048 && url.has_host());
    let url = url.ok_or("expected the address of a machine")?;
    let is_bare = url.path() == "/" && url.query().is_none() && url.fragment().is_none();
    if !is_bare || !url.username().is_empty() || url.password().is_some() {
        return Err("expected an origin without credentials, path, query or fragment");
    }
    let is_here = match url.host() {
        Some(Host::Ipv4(at)) => at.is_loopback(),
        Some(Host::Ipv6(at)) => at.is_loopback(),
        Some(Host::Domain(_)) | None => false,
    };
    if url.scheme() == "https" || url.scheme() == "http" && is_here {
        return Ok(url.origin().ascii_serialization());
    }
    Err("HTTPS required between machines; HTTP allowed only on numeric loopback")
}

fn untrust(tx: &mut Tx, id: &str) -> Result<Done> {
    allow(tx, id, Some(false))?;
    let mut links = list(tx)?;
    links.retain(|link| link.core_id != id);
    tx.put_document(DOCUMENT, &links)?;
    mail::settle(tx)?;
    tx.then(bridge::settle);
    Ok(DONE)
}

/// A machine that comes into the group is linked by hand no longer: its link would outlive its stay. Its agents read here
/// what they could.
pub(super) fn end_with(tx: &mut Tx, roster: &Roster) -> Result<()> {
    let (over, left) = list(tx)?.into_iter().partition::<Vec<_>, _>(|link| roster.member(&link.core_id).is_some());
    for link in &over {
        allow(tx, &link.core_id, Some(link.read_threads == Some(true)))?;
    }
    if over.is_empty() { Ok(()) } else { tx.put_document(DOCUMENT, &left) }
}

/// Goes on with the links of the Boite that this core takes the place of.
pub fn take_over(tx: &mut Tx, links: Vec<Peer>) -> Result<()> {
    let mut all = list(tx)?;
    for link in links {
        let is_whole = keys::name_of(&link.public_key).as_ref() == Some(&link.core_id);
        if is_whole && !all.iter().any(|known| known.core_id == link.core_id) && all.len() < MOST {
            all.push(link);
        }
    }
    tx.put_document(DOCUMENT, &all)
}

/// Somebody linked others there since the last look, or let go of some. [`settled`] follows, once the group is as it was
/// there: a machine that came into it needs no link.
pub fn follow(tx: &mut Tx, there: Vec<Peer>, since: &Since) -> Result<()> {
    let mut all = list(tx)?;
    for id in since.gone(Kind::Link) {
        allow(tx, id, Some(false))?;
        all.retain(|known| known.core_id != id);
    }
    for link in there.into_iter().filter(|link| since.has(Kind::Link, &link.core_id)) {
        if keys::name_of(&link.public_key).as_ref() != Some(&link.core_id) || link.core_id == tx.app.keys.id {
            continue;
        }
        visits::call(tx, &link.core_id)?;
        match all.iter().position(|known| known.core_id == link.core_id) {
            Some(at) => all[at] = link,
            None if all.len() < MOST => all.push(link),
            None => log!("import: the link to a machine stays there: this one has {MOST}"),
        }
    }
    tx.put_document(DOCUMENT, &all)
}

/// What waits for a machine that is linked no longer goes back.
pub fn settled(tx: &mut Tx) -> Result<()> {
    if let Some(roster) = roster(tx)? {
        end_with(tx, &roster)?;
    }
    mail::settle(tx)?;
    tx.then(bridge::settle);
    Ok(())
}

async fn check(app: &'static App, id: String) -> Result<Done> {
    let known = app.read(|view| machine(view, &id));
    let other = known.map_err(|_| Error::Refused("machine is not trusted for coordination".into()))?;
    match ask::ask::<ask::Directory>(app, &other, &Empty {}).await {
        Ok(_) => Ok(DONE),
        Err(Error::Unavailable(why)) => {
            let (here, name) = (own_name(), &other.card.name);
            let url = other.card.addresses.0.first().map(|address| &*address.0).unwrap_or_default();
            log!("agent link {here} -> {name} at {url}: {why}");
            Err(Error::Unavailable(format!(
                "{here} could not verify the agent link to {name} at {url}. Check that both machines can reach each \
                 other's HTTPS address."
            )))
        }
        Err(error) => Err(error),
    }
}
