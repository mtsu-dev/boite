//! Phones, browsers and other computers of the owner: how each is let in, and what it is known by after.
//!
//! The owner's token never leaves this machine. A link holds a grant, which lets one device in within ten minutes. The
//! device leaves its own key with it, which lets it in at every machine of the [group](group), or is told a token if it
//! has none. Either way it is a row of `sessions`, and whoever removes the row ends its connections.

pub mod firewall;
pub mod tailscale;

use crate::{
    App, Caller, designs,
    error::{Error, Result, refuse},
    group,
    keys::{self, signed},
    router::Routes,
    settings::settings,
    store::{Db, Row, Tx, View},
    tickets, token, turns, words,
};
use api::{
    DONE, Done, SessionId, Time, close,
    core::{Credential, DeviceHello, Hello, Named},
    devices::{
        Focus, FocusParams, Link, List, Pair, PairParams, Program, Revoke, RevokeParams, Role, Session, SessionState,
        SessionsUpdated,
    },
    push::Subscription,
    threads::Thread,
};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, time::Duration};

const GRANT: Duration = Duration::from_secs(10 * 60);
/// How long the word of a client counts that somebody looks at it, and since when nobody must have touched it for that
/// word to be worth nothing.
const LOOK: Duration = Duration::from_secs(25);
const IDLE: Duration = Duration::from_secs(45);

/// What is under way at the door. A core that starts again has given no link.
#[derive(Default)]
pub struct Door {
    /// By hash.
    grants: HashMap<String, Grant>,
    /// What was said once and could still be repeated, until when.
    used: HashMap<String, Time>,
}

impl Door {
    /// Whether nobody said this before. It has to be remembered for as long as it would be believed.
    pub fn is_new(&mut self, said: String, until: Time) -> bool {
        let now = Time::now();
        self.used.retain(|_, until| *until >= now);
        self.used.insert(said, until).is_none()
    }

    /// A link that nobody used is worth nothing any more.
    pub fn withdraw(&mut self, grant: &str) {
        self.grants.retain(|hash, known| known.spent.is_some() || *hash != token::hash(grant));
    }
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
    /// Set for one that another machine of the group sent here.
    #[serde(default)]
    pub through: Option<Through>,
    /// Where its notifications go.
    #[serde(default)]
    pub push: Option<Subscription>,
}

impl Paired {
    /// It, as one that asks.
    pub fn caller(&self) -> Caller {
        Caller::Paired(self.session.id, self.session.role)
    }
}

impl Row for Paired {
    const TABLE: &'static str = "sessions";
    const NAME: &'static str = "paired device";
    type Id = SessionId;

    fn id(&self) -> SessionId {
        self.session.id
    }
}

/// Who a client of another machine is in the group, and the address of this one that its token was given for.
#[derive(Serialize, Deserialize)]
pub struct Through {
    pub member: String,
    pub at: String,
}

impl Paired {
    pub fn has_key(&self) -> bool {
        self.device().is_some()
    }

    /// What it is called at every machine, if it has a key.
    pub fn device(&self) -> Option<&str> {
        self.key.strip_prefix(KEY)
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

pub fn link(tx: &mut Tx, PairParams { role }: PairParams) -> Result<Link> {
    let (grant, expires_at) = (token::new(), tx.now + GRANT);
    let address = settings(tx)?.public_url.map_or_else(|| tx.app.reach.url(&tx.app.url), |own| own.0);
    let mut door = tx.app.door.lock();
    door.grants.retain(|_, grant| grant.expires_at > tx.now);
    door.grants.insert(token::hash(&grant), Grant { role, by: tx.caller, expires_at, spent: None });
    Ok(Link { url: format!("{address}/?grant={grant}"), grant, role, expires_at })
}

/// The owner sees every device, and a device only itself.
pub fn list(view: &View) -> Result<Vec<Session>> {
    let shown = |Paired { session, through, .. }| Session { group: session.group || through.is_some(), ..session };
    let rows = view.rows::<Paired>("ORDER BY rowid", [])?.into_iter().map(shown);
    Ok(match view.caller {
        Caller::Paired(own, Role::Device) => {
            rows.filter(|row| row.id == own).map(|row| Session { current: true, ..row }).collect()
        }
        Caller::Paired(own, Role::Owner) => rows.map(|row| Session { current: row.id == own, ..row }).collect(),
        _ => rows.collect(),
    })
}

fn revoke(tx: &mut Tx, RevokeParams { session_id }: RevokeParams) -> Result<Done> {
    end(tx, tx.get(session_id)?)?;
    Ok(DONE)
}

/// Takes a device off the list, and what it could open with it.
fn end(tx: &mut Tx, paired: Paired) -> Result<()> {
    send_away(tx, &paired, if paired.has_key() { close::DEVICE_REVOKED } else { close::UNAUTHORIZED })?;
    group::end(tx, &paired)?;
    tickets::forget_all(tx);
    Ok(())
}

/// Nothing it has opens anything here any more.
pub fn send_away(tx: &mut Tx, paired: &Paired, code: u16) -> Result<()> {
    let session_id = paired.session.id;
    if tx.remove::<Paired>(session_id)? {
        tx.app.door.lock().grants.retain(|_, grant| !is(grant.by, session_id));
        tx.emit(&SessionsUpdated { session_id, state: SessionState::Revoked });
        let key = paired.key.clone();
        tx.then(move |app| {
            app.hub.lock().dismiss(&key, code, "This device was removed.");
            group::stir(app);
        });
    }
    Ok(())
}

/// What is on a screen needs no notification, and what a hand was on since it arrived was seen.
fn focus(
    tx: &mut Tx,
    FocusParams { thread_id, attentive, idle_ms, protected_thread_ids, protect_all_threads }: FocusParams,
) -> Result<Done> {
    let idle = idle_ms.map(|idle| Duration::from_millis(u64::from(idle as u32)));
    if let Some(thread) = thread_id {
        tx.get::<Thread>(thread)?;
        if let Some(idle) = idle {
            tx.execute("DELETE FROM news WHERE thread = ?1 AND at <= ?2", (thread, tx.now - idle))?;
        }
    }
    let looks = attentive && idle.is_none_or(|idle| idle < IDLE);
    let look = thread_id.filter(|_| looks).map(|thread| (thread, tx.now + LOOK));
    let is_writing = thread_id.is_some_and(|thread| protected_thread_ids.contains(&thread.to_string()));
    let client = tx.client;
    if let Some(client) = client {
        // Before the answer leaves, for what another program asks next goes by it.
        let mut hub = tx.app.hub.lock();
        hub.look(client, look);
        hub.writes(client, (!protect_all_threads).then_some(protected_thread_ids));
    }
    tx.then(move |app| {
        if let Some(client) = client {
            turns::show(app, client, thread_id, is_writing);
        }
        look.inspect(|(thread, _)| designs::look(app, *thread));
        app.news.notify_one();
    });
    Ok(DONE)
}

/// Lets in a device that the core before this one knew, by the same token.
pub fn take_over(tx: &mut Tx, device: &Paired) -> Result<()> {
    if known(tx, &device.key)?.is_some() { Ok(()) } else { tx.put(device) }
}

/// What became of one that came in from the Boite before this one: where it wants its notifications now, or nothing when
/// it was removed there.
pub fn follow(tx: &mut Tx, id: SessionId, there: Option<Paired>) -> Result<()> {
    match (tx.find::<Paired>(id)?, there) {
        (Some(here), Some(there)) => tx.put(&Paired { push: there.push, ..here }),
        (Some(here), None) => end(tx, here),
        (None, _) => Ok(()),
    }
}

/// The device a request comes from.
pub fn own(db: &Db, caller: Caller) -> Result<Paired> {
    let Caller::Paired(session, _) = caller else { refuse!("Notifications are for a paired device.") };
    db.get(session)
}

pub fn known(db: &Db, key: &str) -> Result<Option<Paired>> {
    Ok(db.rows::<Paired>("WHERE key = ?1", [key])?.pop())
}

pub fn is(caller: Caller, device: SessionId) -> bool {
    matches!(caller, Caller::Paired(session, _) if session == device)
}

const KEY: &str = "device:";

/// What a device with a key of its own is recognised by. No hash of a token looks like it.
pub fn of_key(id: &str) -> String {
    format!("{KEY}{id}")
}

/// A row for a client that has none yet.
pub fn open(
    tx: &mut Tx,
    key: String,
    name: &str,
    client: &Named,
    role: Role,
    through: Option<Through>,
) -> Result<Paired> {
    let version = words::start(&client.version, 40);
    let client = Program { name: words::start(name, 100), version };
    let id = SessionId::new();
    let session = Session { id, client, role, created_at: tx.now, last_seen_at: tx.now, current: false, group: false };
    let paired = Paired { session, key, through, push: None };
    tx.put(&paired)?;
    tx.emit(&SessionsUpdated { session_id: id, state: SessionState::Created });
    Ok(paired)
}

/// A grant becomes a device, once.
pub fn admit(app: &'static App, given: &str, hello: &Hello) -> Result<Known> {
    let token = token::new();
    let (name, public_key) = match &hello.device {
        Some(DeviceHello::Offer { public_key, name, sig }) => {
            if keys::device_name(public_key).is_none() {
                return Err(Error::Invalid("device.publicKey: expected a raw Ed25519 key in base64url".into()));
            }
            if !signed(public_key, &format!("boite-device-admit\n{given}\n{public_key}"), sig) {
                return Err(Error::Unauthorized("The device did not sign the link it comes with.".into()));
            }
            (name, Some(public_key))
        }
        Some(DeviceHello::Proof { .. }) => {
            return Err(Error::Invalid("device must hold a publicKey with a grant".into()));
        }
        None => (&hello.client.name, None),
    };
    // Without a key or a nonce there is no telling whether it is the same client.
    let who = public_key.or(hello.nonce.as_ref()).map(token::hash);
    let (paired, device) = app.write(|tx| {
        public_key.map_or(Ok(()), |public| group::refuse_removed(tx, app, public, hello.nonce.as_deref()))?;
        let used = || Error::Unauthorized("the pairing link was already used, expired, or never issued".into());
        let door = tx.app.door.lock();
        let grant = door.grants.get(&token::hash(given)).filter(|grant| grant.expires_at > tx.now);
        let grant = grant.ok_or_else(used)?;
        let role = grant.role;
        let mut before = match &grant.spent {
            None => None,
            Some((by, session)) if Some(by) == who.as_ref() => Some(tx.find::<Paired>(*session)?.ok_or_else(used)?),
            Some(_) => return Err(used()),
        };
        drop(door);
        let device = public_key.map(|public| group::admit(tx, public, name, role, None)).transpose()?;
        let key = device.as_deref().map_or_else(|| token::hash(&token), of_key);
        if before.is_none() {
            before = known(tx, &key)?;
        }
        let paired = match before {
            Some(before) => {
                let reason = "This device came back with a new link.";
                let last = before.key.clone();
                tx.then(move |app| app.hub.lock().dismiss(&last, close::UNAUTHORIZED, reason));
                let session = Session { role, last_seen_at: tx.now, ..before.session };
                let paired = Paired { session, key, ..before };
                tx.put(&paired)?;
                paired
            }
            None => open(tx, key, name, &hello.client, role, None)?,
        };
        let spent = Some((who.unwrap_or_default(), paired.session.id));
        tx.app.door.lock().grants.entry(token::hash(given)).and_modify(|grant| grant.spent = spent);
        Ok((paired, device))
    })?;
    let Session { id, role, .. } = paired.session;
    let token = device.is_none().then_some(Credential { id, token });
    Ok(Known { caller: Caller::Paired(id, role), key: paired.key, token, device })
}

/// Whoever is recognised by `key`, if it is a device.
pub fn holder(db: &Db, key: &str) -> Result<Option<Caller>> {
    Ok(known(db, key)?.map(|paired| Caller::Paired(paired.session.id, paired.session.role)))
}

/// It was here until now, unless it was sent away.
pub fn left(tx: &mut Tx, id: SessionId) -> Result<()> {
    if tx.find::<Paired>(id)?.is_some() {
        tx.edit::<Paired>(id, |paired| paired.session.last_seen_at = Time::now())?;
    }
    Ok(())
}

/// A device that proved who it is.
pub fn came(app: &'static App, id: SessionId) -> Result<Known> {
    let paired = app.write(|tx| tx.edit::<Paired>(id, |paired| paired.session.last_seen_at = Time::now()))?;
    Ok(Known::new(Caller::Paired(id, paired.session.role), paired.key))
}
