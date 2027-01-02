//! Secrets: a key a person lends to an agent. The agent asks on a card and gets a reference, which it uses without
//! ever reading the key.
//!
//! The journal has the [cards]. The [values](uses::Value) are here only, in memory: each until the time the person gave
//! it is over, and none longer than the core runs. What shows one again is [masked](mask) where the core hears it.
//! A person can also [paste](pastes) a key where they write, before any agent asks.

mod cards;
pub mod mask;
pub mod pastes;
mod uses;

use crate::{
    App,
    error::{Error, Result, log, refuse},
    files,
    hub::ClientId,
    order,
    router::{Ctx, Routes},
    store::Tx,
    timers::{self, Timer},
    waits::Waits,
};
use api::{
    ProjectId, ThreadId, Time, TurnId,
    core::Overheard,
    incidents::Scope,
    projects::Project,
    secrets::{
        Answer, Ask, CardId, CardStatus, CommandUse, Door, Held, HeldAnswer, HeldChanged, Lifetime, List, Listed,
        Pending, Protect, Revoke, Revoked, SecretHeld, SecretRef, Storage, Use, UseParams, Used,
    },
    threads::{AboutParams, Thread},
    turns::Turn,
};
use mask::Known;
use parking_lot::Mutex;
use pastes::Paste;
use serde_json::{Value as Json, json};
use std::{collections::HashMap, fmt::Display, sync::Arc, time::Duration};
use uses::Value;

const MINUTE: Duration = Duration::from_secs(60);
/// What is meant to be used at once is gone after so many minutes.
const SOON: u32 = 10;

#[derive(Default)]
pub struct Secrets {
    pub known: Known,
    keys: Mutex<HashMap<SecretRef, Lent>>,
    pastes: Mutex<HashMap<SecretRef, Paste>>,
    /// The agents that wait for a card.
    cards: Waits<CardId>,
}

/// A value, and what everybody may know of it.
struct Lent {
    about: SecretHeld,
    value: Arc<Value>,
    turn: TurnId,
    /// Of one that is good for a single use: it has begun.
    is_taken: bool,
    /// Of the same, once the launcher in front of a program refused it: that program, and no other one.
    only_for: Option<Json>,
}

pub fn routes(routes: &mut Routes) {
    routes.call::<Ask, _>(cards::ask);
    routes.write::<Answer>(cards::answer);
    routes.write::<Protect>(pastes::protect);
    routes.read::<Pending>(|view, AboutParams { thread_id }| {
        let cards = cards::cards(view, "true", [])?.into_iter().map(|card| card.request);
        let is_asked = |thread| thread_id.is_none_or(|asked| asked == thread) && !view.hides(thread);
        Ok(cards.filter(|card| is_asked(card.thread_id)).collect())
    });
    routes.call::<Use, _>(lend);
    routes.read::<Held>(|view, AboutParams { thread_id }| {
        thread_id.map_or(Ok(()), |thread| view.get::<Thread>(thread).map(drop))?;
        let is_asked = |thread| thread_id.is_none_or(|asked| asked == thread) && !view.hides(thread);
        Ok(HeldAnswer { held: view.app.secrets.held(|held| is_asked(held.thread_id)) })
    });
    routes.write::<Revoke>(|tx, asked| {
        tx.get::<Thread>(asked.thread_id)?;
        let is_it = |lent: &Lent| lent.about.r#ref == asked.r#ref && lent.about.thread_id == asked.thread_id;
        Ok(Revoked { revoked: erase(tx, is_it) })
    });
    routes.call::<List, _>(list);
}

async fn list(Ctx { app, client, .. }: Ctx, scope: Scope) -> Result<Listed> {
    app.read(|view| match scope {
        Scope { thread_id: Some(thread), .. } => view.get::<Thread>(thread).map(drop),
        Scope { project_id: Some(project), .. } => view.get::<Project>(project).map(drop),
        _ => Err(wrong("projectId", "a thread id or a project id", "expected a thread id or a project id")),
    })?;
    let encrypted = app.hub.lock().overheard(client) == Overheard::Never;
    Ok(Listed { secrets: [], storage: Storage::Memory, encrypted, protect_paste: true })
}

/// A value comes from this machine, or by a way that nobody outside of a private network can read. `otherwise` says it
/// to the person.
pub fn check_link(app: &App, client: Option<ClientId>, otherwise: &str) -> Result<()> {
    if client.is_none_or(|client| app.hub.lock().overheard(client) == Overheard::Anywhere) {
        refuse!({ "field": "connection", "expected": "loopback, a private network, Tailscale or HTTPS" }, "{otherwise}");
    }
    Ok(())
}

/// What is wrong with a parameter, for the form or the agent that it came from.
fn wrong(field: &str, expected: impl Into<Json>, why: impl Display) -> Error {
    Error::Because(format!("{field}: {why}"), json!({ "field": field, "expected": expected.into() }))
}

fn held(
    r#ref: SecretRef,
    request_id: CardId,
    thread_id: ThreadId,
    name: &str,
    lifetime: Lifetime,
    now: Time,
) -> SecretHeld {
    let expires_at = match lifetime {
        Lifetime::Once => Some(now + MINUTE * SOON),
        Lifetime::Hour => Some(now + MINUTE * 60),
        Lifetime::Turn | Lifetime::Conversation => None,
    };
    SecretHeld {
        r#ref,
        request_id,
        thread_id,
        name: name.into(),
        lifetime,
        created_at: now,
        expires_at,
        uses: 0,
        last_used_at: None,
    }
}

/// Has the core hold a value that was given in this turn.
fn keep(tx: &mut Tx, turn: TurnId, about: SecretHeld, value: Value) {
    let (secrets, thread) = (&tx.app.secrets, about.thread_id);
    value.cover(&secrets.known, &about.name);
    secrets
        .keys
        .lock()
        .insert(about.r#ref.clone(), Lent { about, value: Arc::new(value), turn, is_taken: false, only_for: None });
    tell(tx, thread);
}

/// Forgets the values these are about. Gives whether there was one.
fn erase(tx: &mut Tx, mut which: impl FnMut(&Lent) -> bool) -> bool {
    let mut threads: Vec<_> = {
        let mut keys = tx.app.secrets.keys.lock();
        keys.extract_if(|_, lent| which(lent)).map(|(_, lent)| lent.about.thread_id).collect()
    };
    threads.sort_unstable();
    threads.dedup();
    threads.iter().for_each(|thread| tell(tx, *thread));
    !threads.is_empty()
}

fn tell(tx: &mut Tx, thread_id: ThreadId) {
    let held = tx.app.secrets.held(|held| held.thread_id == thread_id);
    tx.emit(&HeldChanged { thread_id, held });
}

impl Secrets {
    fn held(&self, which: impl Fn(&SecretHeld) -> bool) -> Vec<SecretHeld> {
        let keys = self.keys.lock();
        let mut held: Vec<_> = keys.values().map(|lent| &lent.about).filter(|held| which(held)).cloned().collect();
        order::by_key(&mut held, |held| held.created_at);
        held
    }

    /// For a use of it in this conversation. One that is good for a single use is not there for another meanwhile.
    fn take(&self, thread: ThreadId, r#ref: &SecretRef, now: Time) -> Result<Arc<Value>> {
        let mut keys = self.keys.lock();
        let Some(lent) = keys.get_mut(r#ref) else { return Err(gone()) };
        if lent.about.thread_id != thread {
            let why = "this secret belongs to another conversation";
            return Err(wrong("ref", "a ref this conversation received", why));
        }
        if lent.is_taken {
            return Err(wrong("ref", "an unused ref", "this single-use secret is already in use"));
        }
        lent.check(now)?;
        lent.is_taken = lent.about.lifetime == Lifetime::Once;
        Ok(lent.value.clone())
    }

    fn check(&self, r#ref: &SecretRef, now: Time) -> Result<()> {
        self.keys.lock().get(r#ref).ok_or_else(gone)?.check(now)
    }

    /// The core ends, and its memory outlives it by a moment.
    pub fn wipe(&self) {
        self.keys.lock().clear();
        self.pastes.lock().clear();
    }
}

impl Lent {
    fn is_over(&self, now: Time) -> bool {
        self.about.expires_at.is_some_and(|at| at <= now)
    }

    fn check(&self, now: Time) -> Result<()> {
        if self.is_over(now) {
            let after = if self.about.lifetime == Lifetime::Hour { "an hour" } else { "ten minutes" };
            let why = format!("this secret expired after {after} and was erased; ask for it again");
            return Err(wrong("ref", "a live ref", why));
        }
        Ok(())
    }
}

/// A value on its way out. Until it is [given](Self::given), nothing happened to it.
struct Loan {
    app: &'static App,
    r#ref: SecretRef,
    value: Arc<Value>,
}

impl Loan {
    /// Whether it may still go, asked right before it does.
    fn check(&self) -> Result<()> {
        self.app.secrets.check(&self.r#ref, Time::now())
    }

    /// Whether this program may have it.
    fn is_for(&self, program: &Json) -> Result<()> {
        let keys = self.app.secrets.keys.lock();
        if keys.get(&self.r#ref).and_then(|lent| lent.only_for.as_ref()).is_some_and(|only| only != program) {
            refuse!(
                { "field": "use", "expected": "the original action, command, args and cwd" },
                "ref: retry the same recipient after a launcher version refusal, or ask for a new ref"
            );
        }
        Ok(())
    }

    fn keep_for(&self, program: Json) {
        if let Some(lent) = self.app.secrets.keys.lock().get_mut(&self.r#ref).filter(|lent| lent.is_taken) {
            lent.only_for.get_or_insert(program);
        }
    }

    /// It went.
    fn given(&self) {
        let told = self.app.write(|tx| {
            let mut keys = tx.app.secrets.keys.lock();
            let Some(lent) = keys.get_mut(&self.r#ref) else { return Ok(()) };
            (lent.about.uses, lent.about.last_used_at) = (lent.about.uses + 1, Some(tx.now));
            let thread = lent.about.thread_id;
            if lent.is_taken {
                keys.remove(&self.r#ref);
            }
            drop(keys);
            tell(tx, thread);
            Ok(())
        });
        told.unwrap_or_else(|error| log!("nobody hears that a key was used: {error:?}"));
    }
}

impl Drop for Loan {
    fn drop(&mut self) {
        if let Some(lent) = self.app.secrets.keys.lock().get_mut(&self.r#ref) {
            lent.is_taken = false;
        }
    }
}

fn gone() -> Error {
    wrong("ref", "a live ref", "this secret was erased or never existed; ask for it again")
}

async fn lend(ctx: Ctx, asked: UseParams) -> Result<Used> {
    let thread_id = asked.thread_id;
    if ctx.app.read(|view| view.get::<Thread>(thread_id))?.archived {
        refuse!(
            { "threadId": thread_id, "field": "archived", "expected": false },
            "an archived conversation uses no secret"
        );
    }
    let cwd = files::folder(ctx.app, thread_id).await?;
    let value = ctx.app.secrets.take(thread_id, &asked.r#ref, Time::now())?;
    let loan = Loan { app: ctx.app, value, r#ref: asked.r#ref };
    Ok(match asked.r#use {
        Door::Write(asked) => {
            let (path, replaced) = uses::write(&cwd, asked, loan).await?;
            Used::Write { path: path.to_string_lossy().into(), replaced }
        }
        Door::Run(CommandUse { check_args: Some(_), .. }) => {
            let why = "expected a list of strings for a pipe recipient check";
            return Err(wrong("checkArgs", "string[] on pipe", why));
        }
        Door::Run(CommandUse { r#as: None, .. }) => return Err(uses::not_a_variable("as")),
        Door::Run(asked) => Used::Run(uses::run(ctx, &cwd, asked, loan).await?),
        Door::Pipe(asked) => Used::Pipe(uses::run(ctx, &cwd, CommandUse { r#as: None, ..asked }, loan).await?),
    })
}

/// A turn is over, and with it its cards and what was lent for it.
pub fn turn_over(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let (thread, id) = (turn.thread_id, turn.id);
    // Only the one that runs has cards.
    if turn.started_at.is_some() {
        cards::close_all(tx, CardStatus::Cancelled, "thread = ?1", [thread])?;
    }
    pastes::forget(tx, |place| place.is_sent_for(id));
    erase(tx, |lent| lent.turn == id && matches!(lent.about.lifetime, Lifetime::Once | Lifetime::Turn));
    Ok(())
}

/// A conversation goes away. Nothing that was lent to it stays.
pub fn conversation_over(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    cards::close_all(tx, CardStatus::Cancelled, "thread = ?1", [thread])?;
    tx.execute("DELETE FROM secret_requests WHERE thread = ?1", [thread])?;
    pastes::forget(tx, |place| place.is_in(thread));
    erase(tx, |lent| lent.about.thread_id == thread);
    Ok(())
}

/// A project goes away, and with it what was pasted for the conversations it was yet to have.
pub fn project_over(tx: &Tx, project: ProjectId) {
    pastes::forget(tx, |place| place.is_for_new_in(project));
}

/// Closes the cards that waited too long, and erases the values whose time is over.
pub fn review(tx: &mut Tx) -> Result<()> {
    let now = tx.now;
    cards::close_all(tx, CardStatus::TimedOut, "data ->> 'expiresAt' <= ?1", [now])?;
    pastes::review(tx)?;
    erase(tx, |lent| lent.is_over(now));
    set_timer(tx)
}

/// For whatever is over first.
fn set_timer(tx: &mut Tx) -> Result<()> {
    let cards = cards::cards(tx, "true", [])?.into_iter().map(|card| card.request.expires_at);
    let keys = tx.app.secrets.held(|_| true).into_iter().filter_map(|held| held.expires_at);
    let pastes: Vec<_> = tx.app.secrets.pastes.lock().values().filter_map(|paste| paste.place.until()).collect();
    cards.chain(keys).chain(pastes).min().map_or(Ok(()), |at| timers::set(tx, &Timer::Secrets, at))
}

/// The agents that waited for a card lost sight of it with the last core.
pub fn recover(app: &'static App) -> Result<()> {
    app.write(|tx| {
        cards::close_all(tx, CardStatus::Cancelled, "true", [])?;
        tx.execute("DELETE FROM secret_requests", [])?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::secrets::Typed;

    #[test]
    fn a_key_is_refused_once_its_time_is_over() {
        let (now, thread) = (Time::now(), ThreadId::new());
        for (lifetime, minutes) in [(Lifetime::Once, Some(10)), (Lifetime::Hour, Some(60)), (Lifetime::Turn, None)] {
            let (secrets, own) = (Secrets::default(), SecretRef::new(""));
            let typed: Typed = serde_json::from_str("\"a-key-of-a-person\"").unwrap();
            let about = held(own.clone(), CardId::new(), thread, "KEY", lifetime, now);
            let lent = Lent {
                about,
                value: Arc::new(Value::new(typed).unwrap()),
                turn: TurnId::new(),
                is_taken: false,
                only_for: None,
            };
            secrets.keys.lock().insert(own.clone(), lent);

            assert!(secrets.take(ThreadId::new(), &own, now).is_err(), "of another conversation");
            assert!(secrets.take(thread, &own, now).is_ok());
            assert_eq!(secrets.take(thread, &own, now).is_err(), lifetime == Lifetime::Once, "while it is used");
            let after = MINUTE * minutes.unwrap_or(60 * 24);
            assert!(secrets.check(&own, now + (after - Duration::from_millis(1))).is_ok(), "{lifetime:?}");
            assert_eq!(secrets.check(&own, now + after).is_err(), minutes.is_some(), "{lifetime:?}");
        }
    }
}
