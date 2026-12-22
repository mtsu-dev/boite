//! Phones, browsers and other computers of the owner: how each is let in, and what it is known by after.
//!
//! The owner's token never leaves this machine. A link holds a grant, which lets one device in within ten minutes. The
//! device leaves its own key with it and signs with that from then on, or is told a token if it has none. Either way
//! it is a row of `sessions`, and whoever removes the row ends its connections.

pub mod tailscale;

use crate::{
    App, Caller, designs,
    error::{Error, Result, refuse},
    keys::{Keys, signed},
    router::Routes,
    settings::settings,
    store::{Db, Row, Tx, View},
    token,
};
use api::{
    DONE, Done, SessionId, Time, close,
    core::{Credential, DeviceHello, Hello},
    devices::{
        Focus, FocusParams, Link, List, Pair, PairParams, Program, Revoke, RevokeParams, Role, Session, SessionState,
        SessionsUpdated,
    },
    push::Subscription,
    threads::Thread,
};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD as BASE64};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{collections::HashMap, time::Duration};

const GRANT: Duration = Duration::from_secs(10 * 60);
/// How long the word of a client counts that somebody looks at it, and since when nobody must have touched it for that
/// word to be worth nothing.
const LOOK: Duration = Duration::from_secs(25);
const IDLE: Duration = Duration::from_secs(45);
/// How far the clock of a device may be from ours.
const SKEW: Duration = Duration::from_secs(2 * 60);

/// What is under way at the door. A core that starts again has given no link.
#[derive(Default)]
pub struct Door {
    /// By hash.
    grants: HashMap<String, Grant>,
    /// The signatures that came in and could still be repeated, until when.
    used: HashMap<String, Time>,
}

struct Grant {
    role: Role,
    /// Who made the link. It is worth nothing once they are sent away.
    by: Caller,
    expires_at: Time,
    /// By whom, and what it became. The same one may ask again, for the first answer can get lost on its way.
    spent: Option<(String, SessionId)>,
}

/// A device as it is kept.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Paired {
    #[serde(flatten)]
    pub session: Session,
    /// What it is recognised by: the hash of its token, or the [name](of_key) of its own key.
    key: String,
    #[serde(default)]
    public_key: Option<String>,
    /// Where its notifications go.
    #[serde(default)]
    pub push: Option<Subscription>,
}

impl Row for Paired {
    const TABLE: &'static str = "sessions";
    const NAME: &'static str = "paired device";
    type Id = SessionId;

    fn id(&self) -> SessionId {
        self.session.id
    }
}

impl Paired {
    pub fn has_key(&self) -> bool {
        self.public_key.is_some()
    }
}

/// Whoever said who they are.
pub struct Known {
    pub caller: Caller,
    /// What stands for the token or the key that proves it.
    pub key: String,
    /// What a client that came with a grant uses from now on.
    pub token: Option<Credential>,
    pub device: Option<String>,
}

impl Known {
    pub fn new(caller: Caller, key: String) -> Self {
        Self { caller, key, token: None, device: None }
    }
}

pub fn routes(routes: &mut Routes) {
    routes.write::<Pair>(link);
    routes.read::<List>(|view, _| list(view));
    routes.write::<Revoke>(revoke);
    routes.write::<Focus>(focus);
}

fn link(tx: &mut Tx, PairParams { role }: PairParams) -> Result<Link> {
    let (grant, expires_at) = (token::new(), tx.now + GRANT);
    let address = settings(tx)?.public_url.map_or_else(|| tx.app.reach.url(&tx.app.url), |own| own.0);
    let mut door = tx.app.door.lock();
    door.grants.retain(|_, grant| grant.expires_at > tx.now);
    door.grants.insert(token::hash(&grant), Grant { role, by: tx.caller, expires_at, spent: None });
    Ok(Link { url: format!("{address}/?grant={grant}"), grant, role, expires_at })
}

/// The owner sees every device, and a device only itself.
fn list(view: &View) -> Result<Vec<Session>> {
    let rows = view.rows::<Paired>("ORDER BY rowid", [])?.into_iter().map(|paired| paired.session);
    Ok(match view.caller {
        Caller::Paired(own, Role::Device) => {
            rows.filter(|row| row.id == own).map(|row| Session { current: true, ..row }).collect()
        }
        Caller::Paired(own, Role::Owner) => rows.map(|row| Session { current: row.id == own, ..row }).collect(),
        _ => rows.collect(),
    })
}

fn revoke(tx: &mut Tx, RevokeParams { session_id }: RevokeParams) -> Result<Done> {
    let paired = tx.get::<Paired>(session_id)?;
    tx.remove::<Paired>(session_id)?;
    tx.app.door.lock().grants.retain(|_, grant| !is(grant.by, session_id));
    tx.emit(&SessionsUpdated { session_id, state: SessionState::Revoked });
    let code = if paired.has_key() { close::DEVICE_REVOKED } else { close::UNAUTHORIZED };
    tx.then(move |app| app.hub.lock().dismiss(&paired.key, code, "This device was removed."));
    Ok(DONE)
}

/// What is on a screen needs no notification, and what a hand was on since it arrived was seen.
fn focus(tx: &mut Tx, FocusParams { thread_id, attentive, idle_ms }: FocusParams) -> Result<Done> {
    let idle = idle_ms.map(|idle| Duration::from_millis(u64::from(idle as u32)));
    if let Some(thread) = thread_id {
        tx.get::<Thread>(thread)?;
        if let Some(idle) = idle {
            tx.execute(
                "DELETE FROM news WHERE thread = ?1 AND at <= ?2",
                (thread, tx.now.0 - idle.as_millis() as i64),
            )?;
        }
    }
    let looks = attentive && idle.is_none_or(|idle| idle < IDLE);
    let look = thread_id.filter(|_| looks).map(|thread| (thread, tx.now + LOOK));
    let client = tx.client;
    tx.then(move |app| {
        client.inspect(|client| app.hub.lock().look(*client, look));
        look.inspect(|(thread, _)| designs::look(app, *thread));
        app.news.notify_one();
    });
    Ok(DONE)
}

/// Lets in a device that the core before this one knew, by the same token or key.
pub fn take_over(tx: &mut Tx, device: &Paired) -> Result<()> {
    if known(tx, &device.key)?.is_some() { Ok(()) } else { tx.put(device) }
}

/// The device a request comes from.
pub fn own(db: &Db, caller: Caller) -> Result<Paired> {
    let Caller::Paired(session, _) = caller else { refuse!("Notifications are for a paired device.") };
    db.get(session)
}

fn known(db: &Db, key: &str) -> Result<Option<Paired>> {
    Ok(db.rows::<Paired>("WHERE key = ?1", [key])?.pop())
}

pub fn is(caller: Caller, device: SessionId) -> bool {
    matches!(caller, Caller::Paired(session, _) if session == device)
}

/// What a device with a key of its own is recognised by. No hash of a token looks like it.
fn of_key(id: &str) -> String {
    format!("device:{id}")
}

/// A grant becomes a device, once.
pub fn admit(app: &'static App, grant: &str, hello: &Hello) -> Result<Known> {
    if hello.nonce.as_ref().is_some_and(|nonce| !(16..=256).contains(&nonce.len())) {
        return Err(Error::Invalid("nonce must have 16 to 256 characters".into()));
    }
    let token = token::new();
    let (key, name, public_key, device) = match &hello.device {
        Some(DeviceHello::Offer { public_key, name, sig }) => {
            if !signed(public_key, &format!("boite-device-admit\n{grant}\n{public_key}"), sig) {
                return Err(Error::Unauthorized("The device did not sign the link it comes with.".into()));
            }
            let id = token::hash(BASE64.decode(public_key)?);
            (of_key(&id), name.clone(), Some(public_key.clone()), Some(id))
        }
        Some(DeviceHello::Proof { .. }) => {
            return Err(Error::Invalid("device must hold a publicKey with a grant".into()));
        }
        None => (token::hash(&token), hello.client.name.clone(), None, None),
    };
    let version = hello.client.version.chars().take(40).collect();
    let client = Program { name: name.chars().take(100).collect(), version };
    // Without a key or a nonce there is no telling whether it is the same client.
    let who = device.as_ref().map(|_| key.clone()).or(hello.nonce.as_ref().map(token::hash));
    let session = app.write(|tx| {
        let used = || Error::Unauthorized("The pairing link was already used, expired, or never issued.".into());
        let mut door = tx.app.door.lock();
        let grant = door.grants.get_mut(&token::hash(grant)).filter(|grant| grant.expires_at > tx.now);
        let grant = grant.ok_or_else(used)?;
        let before = match &grant.spent {
            None => known(tx, &key)?,
            Some((by, session)) if Some(by) == who.as_ref() => Some(tx.find::<Paired>(*session)?.ok_or_else(used)?),
            Some(_) => return Err(used()),
        };
        let (id, created_at) =
            before.as_ref().map_or((SessionId::new(), tx.now), |before| (before.session.id, before.session.created_at));
        let session = Session { id, client, role: grant.role, created_at, last_seen_at: tx.now, current: false };
        grant.spent = who.or(Some(String::new())).map(|who| (who, id));
        drop(door);
        let push = match before {
            Some(Paired { key, push, .. }) => {
                let reason = "This device came back with a new link.";
                tx.then(move |app| app.hub.lock().dismiss(&key, close::UNAUTHORIZED, reason));
                push
            }
            None => {
                tx.emit(&SessionsUpdated { session_id: id, state: SessionState::Created });
                None
            }
        };
        tx.put(&Paired { session: session.clone(), key: key.clone(), public_key, push })?;
        Ok(session)
    })?;
    let token = device.is_none().then_some(Credential { id: session.id, token });
    Ok(Known { caller: Caller::Paired(session.id, session.role), key, token, device })
}

/// A device that has a key signs for this core, at this moment, and never the same thing twice.
pub fn with_key(app: &'static App, id: &str, at: Time, nonce: &str, signature: &str) -> Result<Known> {
    if !(16..=64).contains(&nonce.len()) {
        return Err(Error::Invalid("device.nonce must have 16 to 64 characters".into()));
    }
    // It goes into something this core signs.
    if id.len() != 64 || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(Error::Invalid("device.id must be the SHA-256 of the key of the device".into()));
    }
    let Keys { id: core, public, .. } = &app.keys;
    let Some(paired) = app.read(|view| known(view, &of_key(id)))? else {
        // It forgets its key on our signature only: anybody could stand at this address and say so.
        let sig = app.keys.sign(&format!("boite-group-device-revoked\n{core}\n{nonce}\n{id}"));
        return Err(Error::Removed(json!({ "reason": "device-revoked", "publicKey": public, "sig": sig })));
    };
    let now = Time::now();
    if now.0.abs_diff(at.0) > SKEW.as_millis() as u64 {
        refuse!("The clocks of this device and of this machine are more than two minutes apart. Set the wrong one.");
    }
    let said = format!("boite-device-hello\n{core}\n{}\n{nonce}", at.0);
    if !paired.public_key.as_ref().is_some_and(|public| signed(public, &said, signature)) {
        return Err(Error::Unauthorized("This device did not sign for this machine.".into()));
    }
    let mut door = app.door.lock();
    door.used.retain(|_, until| *until >= now);
    if door.used.insert(said, at + SKEW).is_some() {
        refuse!("This signature was already used.");
    }
    drop(door);
    came(app, paired.session.id)
}

/// Whoever is recognised by `key`, if it is a device.
pub fn holder(db: &Db, key: &str) -> Result<Option<Caller>> {
    Ok(known(db, key)?.map(|paired| Caller::Paired(paired.session.id, paired.session.role)))
}

/// A device that proved who it is.
pub fn came(app: &'static App, id: SessionId) -> Result<Known> {
    let paired = app.write(|tx| tx.edit::<Paired>(id, |paired| paired.session.last_seen_at = Time::now()))?;
    Ok(Known::new(Caller::Paired(id, paired.session.role), paired.key))
}
