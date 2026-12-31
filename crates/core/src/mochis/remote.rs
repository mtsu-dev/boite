//! Remote access: an agent outside Boite that a person lets talk to one mochi, over MCP.
//!
//! What it sends is a [fact](super::wakes) that begins a turn of its own, for the last message of that turn is what it
//! reads: nothing else a mochi had to hear may be in it. It comes in by the [door](door), and [notices](notices) tell it
//! that there is something to read.

mod door;
mod notices;
mod talk;

pub use door::{Calls, ROUTE, answer};
pub use notices::due;
pub use talk::{began, ended, forget_closed, is_awaited, is_from_one, label};

use super::{Mochi, wakes, words::text};
use crate::{
    error::{Error, Result, refuse},
    mcp::safe::{Key, Safe},
    policy,
    router::Routes,
    secrets::check_link,
    settings::settings,
    store::{Db, Document, Row, Tx},
    timers::{self, Timer},
    token,
};
use api::{
    MochiId, RemoteId, Removed,
    mochis::Standing,
    policy::Rule,
    remote::{Access, AccessParams, Leave, Notify, Remove, Rotate, Rotated, Save, SaveParams, Saved, Try},
};
use hyper::Uri;
use serde_json::json;
use talk::Talk;

/// How many one mochi has.
pub const MOST: usize = 4;

impl Row for Access {
    const TABLE: &'static str = "remotes";
    const NAME: &'static str = "remote access";
    type Id = RemoteId;

    fn id(&self) -> RemoteId {
        self.id
    }

    fn written(&self, _: String, tx: &mut Tx) {
        tx.mochis_changed();
    }
}

pub fn routes(routes: &mut Routes) {
    routes.write::<Save>(save);
    routes.write::<Rotate>(|tx, AccessParams { access_id }| {
        check_open(tx)?;
        let link = "accessId: rotate a remote access token over HTTPS, Tailscale, a private network or the local app";
        check_link(tx.app, tx.client, link)?;
        let (access, token) = (tx.get::<Access>(access_id)?, token::new());
        Safe::change(tx.app, |held| held.remotes.entry(access_id).or_default().token = token::hash(&token))?;
        Ok(Rotated { access, token })
    });
    routes.write::<Remove>(|tx, AccessParams { access_id }| {
        let access = tx.get::<Access>(access_id)?;
        forget(tx, access_id)?;
        wakes::consider(tx, access.agent_id)?;
        Ok(Removed { removed: true })
    });
    routes.call::<Try, _>(notices::test);
    routes.write::<Leave>(talk::leave);
}

pub fn of(db: &Db, mochi: MochiId) -> Result<Vec<Access>> {
    db.rows("WHERE mochi = ?1 ORDER BY rowid", [mochi])
}

pub fn forget(tx: &mut Tx, id: RemoteId) -> Result<()> {
    tx.remove::<Access>(id)?;
    Talk::forget(tx, id)?;
    timers::unset(tx, &Timer::Notice(id))?;
    tx.mochis_changed();
    // Last: while its key cannot be erased, the access stays, and its person hears of it.
    Safe::change(tx.app, |held| held.remotes.remove(&id)).map(drop)
}

/// Whether the person turned this on, and the administrator of the machine lets it be.
fn check_open(db: &Db) -> Result<()> {
    policy::check(Rule::MochiRemoteAccess)?;
    if !settings(db)?.remote_access {
        refuse!("remoteAccess is off. Turn on Remote access in Settings, Experiments.");
    }
    Ok(())
}

/// One that is on, of a mochi that is still there.
fn live(db: &Db, id: RemoteId) -> Result<Option<(Access, Mochi)>> {
    let Some(access) = db.find::<Access>(id)?.filter(|access| access.enabled && check_open(db).is_ok()) else {
        return Ok(None);
    };
    let mochi = db.find::<Mochi>(access.agent_id)?;
    Ok(mochi.filter(|mochi| mochi.profile.own.status != Standing::Archived).map(|mochi| (access, mochi)))
}

/// Those that a person sees, or that a mochi sees of its own: the rest of an address may be a secret.
pub fn shown(db: &Db, own: Option<&[Mochi]>) -> Result<Vec<Access>> {
    let Some(own) = own else { return db.rows("ORDER BY rowid", []) };
    let mut all = own.iter().map(|mochi| of(db, mochi.profile.id)).collect::<Result<Vec<_>>>()?.concat();
    for access in &mut all {
        let uri = access.notify.url.take().and_then(|url| url.parse::<Uri>().ok());
        access.notify.url = uri.and_then(|uri| Some(format!("{}://{}", uri.scheme_str()?, uri.authority()?)));
    }
    Ok(all)
}

/// What a mochi knows of it.
pub fn section(db: &Db, mochi: MochiId) -> Result<String> {
    let names: Vec<_> = match check_open(db) {
        Ok(()) => of(db, mochi)?.iter().filter(|one| one.enabled).map(|one| json!(one.name).to_string()).collect(),
        Err(_) => vec![],
    };
    if names.is_empty() {
        return Ok(String::new());
    }
    Ok(format!(
        "Remote access: outside agents reach you over MCP, not the user: {}. What they send arrives as an event labelled \"Remote access\"; your last message of that turn is the reply they read. `boite mochi notice <text> [--access <name>]` leaves them a note and wakes them.",
        names.join(", ")
    ))
}

fn save(tx: &mut Tx, SaveParams { id, expected_revision, value }: SaveParams) -> Result<Saved> {
    check_open(tx)?;
    let name = text("value.name", &value.name, 40, true)?;
    let url =
        value.notify_url.as_deref().map(str::trim).filter(|url| !url.is_empty()).map(notices::address).transpose()?;
    let header = match &value.notify_header {
        Some(Some(line)) => Some(Some(notices::header(line).map(|(name, value)| format!("{name}: {value}"))?)),
        Some(None) => Some(None),
        None => None,
    };
    let mochi = tx.get::<Mochi>(value.agent_id)?;
    if mochi.profile.own.status == Standing::Archived {
        refuse!({ "says": "mochi-archived", "name": mochi.name() }, "{} is archived.", mochi.name());
    }
    let before = id.map(|id| tx.get::<Access>(id)).transpose()?;
    if let Some(Access { id, agent_id, revision, config_revision, .. }) = &before {
        if *agent_id != value.agent_id {
            refuse!({ "says": "remote-mochi" }, "A remote access stays with its mochi. Make another one.");
        }
        let seen = expected_revision.unwrap_or_default();
        if !(config_revision.unwrap_or(*revision)..=*revision).contains(&seen) {
            let about = json!({ "kind": "remote", "id": id, "expectedRevision": revision });
            return Err(Error::Because(format!("remote {id}: expected revision {revision}, received {seen}"), about));
        }
    }
    let mut others = of(tx, value.agent_id)?;
    others.retain(|other| Some(other.id) != id);
    if before.is_none() && others.len() >= MOST {
        refuse!(
            { "says": "remote-full", "name": mochi.name(), "max": MOST },
            "{} has {MOST} remote accesses, and a mochi has at most {MOST}.",
            mochi.name()
        );
    }
    if others.iter().any(|other| other.name.to_lowercase() == name.to_lowercase()) {
        refuse!("value.name: {} already has a remote access named {name}.", mochi.name());
    }
    // A token is shown once and a header is typed: neither travels where somebody reads along.
    if before.is_none() || matches!(header, Some(Some(_))) {
        let link = "agents.remote.save: create a remote access or set its notify header over HTTPS, Tailscale, a private network or the local app";
        check_link(tx.app, tx.client, link)?;
    }
    let token = before.is_none().then(token::new);
    let (id, revision, created_at) =
        before.as_ref().map_or((RemoteId::new(), 0, tx.now), |before| (before.id, before.revision, before.created_at));
    let has_header = Safe::change(tx.app, |held| {
        let key = held.remotes.entry(id).or_default();
        if let Some(token) = &token {
            key.token = token::hash(token);
        }
        if let Some(header) = header {
            key.header = header;
        }
        key.header.is_some()
    })?;
    let access = Access {
        id,
        revision: revision + 1,
        created_at,
        updated_at: tx.now,
        agent_id: value.agent_id,
        name,
        enabled: value.enabled,
        config_revision: Some(revision + 1),
        endpoint_path: format!("{ROUTE}{id}"),
        notify: Notify { url, has_header, on_reply: value.on_reply },
        last_call: before.as_ref().and_then(|before| before.last_call),
        last_notice: before.as_ref().and_then(|before| before.last_notice),
        has_token: true,
    };
    tx.put(&access)?;
    // What waits for a mochi that it may not reach any more ends here.
    wakes::consider(tx, access.agent_id)?;
    Ok(Saved { access, token })
}

/// One that comes from the Boite before this one.
pub struct Former {
    pub access: Access,
    pub key: Option<Key>,
    /// The last cursor there: an outside agent reads on from the one it saw.
    pub seq: u64,
}

/// Unless it `goes_on` here, the person turns it on: that Boite may still answer there.
pub fn take_over(tx: &mut Tx, Former { access, key, seq }: Former, goes_on: bool) -> Result<()> {
    let notify = Notify { has_header: key.as_ref().is_some_and(|key| key.header.is_some()), ..access.notify };
    let access = Access { enabled: access.enabled && goes_on, has_token: key.is_some(), notify, ..access };
    if let Some(key) = key {
        Safe::change(tx.app, |held| held.remotes.insert(access.id, key))?;
    }
    Talk::after(seq).put(tx, access.id)?;
    tx.put(&access)
}

/// One that answered in the Boite before this one while it was here too: whoever reads there goes on from the last cursor
/// of there.
pub fn again(tx: &mut Tx, Former { access, seq, .. }: &Former) -> Result<()> {
    if tx.find::<Access>(access.id)?.is_none() {
        return Ok(());
    }
    let mut talk = Talk::of(tx, access.id)?;
    if talk.seq >= *seq {
        return Ok(());
    }
    talk.seq = *seq;
    talk.put(tx, access.id)
}

/// One that its person changed there, or whose key they did: `opens` says so.
pub fn changed(tx: &mut Tx, former: Former, is_other: bool, opens: bool) -> Result<()> {
    let Some(here) = tx.find::<Access>(former.access.id)? else {
        return if is_other { take_over(tx, former, true) } else { Ok(()) };
    };
    let (id, talk, there) = (here.id, Talk::of(tx, here.id)?, former.access);
    let key = if opens || !here.has_token { former.key } else { Some(tx.app.mcp.safe.remote(id)) };
    let revision = here.revision.max(there.revision) + 1;
    let own = if is_other { there } else { here };
    let access = Access { revision, config_revision: Some(revision), updated_at: tx.now, ..own };
    take_over(tx, Former { access, key, seq: 0 }, true)?;
    // What was said over it here is still there to be read.
    talk.put(tx, id)
}
