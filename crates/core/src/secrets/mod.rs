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
    router::{Ctx, Routes},
    store::Tx,
    timers::{self, Timer},
};
use api::{
    RequestId, ThreadId, Time, TurnId,
    secrets::{
        AboutParams, Answer, Ask, CardStatus, CommandUse, Door, Held, HeldAnswer, HeldChanged, Lifetime, List, Listed,
        Pending, Protect, Revoke, Revoked, ScopeParams, SecretHeld, SecretRef, Storage, Use, UseParams, Used,
    },
    threads::Thread,
    turns::Turn,
};
use mask::Known;
use parking_lot::Mutex;
use pastes::Paste;
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::sync::Notify;
use uses::Value;

const MINUTE: Duration = Duration::from_secs(60);
/// What is meant to be used at once is gone after so many minutes.
const SOON: u32 = 10;

#[derive(Default)]
pub struct Secrets {
    pub known: Known,
    keys: Mutex<HashMap<SecretRef, Lent>>,
    pastes: Mutex<HashMap<SecretRef, Paste>>,
    /// The cards that agents wait for: each as often as somebody does.
    waiting: Mutex<Vec<RequestId>>,
    /// Rung when a card closes.
    closed: Notify,
}

/// A value, and what everybody may know of it.
struct Lent {
    about: SecretHeld,
    value: Arc<Value>,
    turn: TurnId,
    /// Of one that is good for a single use: it has begun.
    is_taken: bool,
}

pub fn routes(routes: &mut Routes) {
    routes.call::<Ask, _>(cards::ask);
    routes.write::<Answer>(cards::answer);
    routes.write::<Protect>(pastes::protect);
    routes.read::<Pending>(|view, AboutParams { thread_id }| {
        let cards = cards::cards(view, "true", [])?.into_iter().map(|card| card.request);
        Ok(cards.filter(|card| thread_id.is_none_or(|thread| thread == card.thread_id)).collect())
    });
    routes.call::<Use, _>(lend);
    routes.read::<Held>(|view, AboutParams { thread_id }| {
        thread_id.map_or(Ok(()), |thread| view.get::<Thread>(thread).map(drop))?;
        Ok(HeldAnswer { held: view.app.secrets.held(|held| thread_id.is_none_or(|thread| thread == held.thread_id)) })
    });
    routes.write::<Revoke>(|tx, asked| {
        tx.get::<Thread>(asked.thread_id)?;
        let is_it = |lent: &Lent| lent.about.r#ref == asked.r#ref && lent.about.thread_id == asked.thread_id;
        Ok(Revoked { revoked: erase(tx, is_it) })
    });
    routes.call::<List, _>(list);
}

async fn list(Ctx { app, client, .. }: Ctx, _: ScopeParams) -> Result<Listed> {
    let encrypted = app.hub.lock().is_sealed(client);
    Ok(Listed { secrets: [], storage: Storage::Memory, encrypted, protect_paste: true })
}

/// A value comes only from this machine, or through a link that is as good.
pub fn check_link(app: &App, client: Option<ClientId>) -> Result<()> {
    if !client.is_some_and(|client| app.hub.lock().is_sealed(client)) {
        refuse!("A key only travels where nobody else can read it: type it on the computer itself, or over HTTPS.");
    }
    Ok(())
}

fn held(
    r#ref: SecretRef,
    request_id: RequestId,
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
    secrets.keys.lock().insert(about.r#ref.clone(), Lent { about, value: Arc::new(value), turn, is_taken: false });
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
        held.sort_by_key(|held| held.created_at);
        held
    }

    /// For a use of it in this conversation. One that is good for a single use is not there for another meanwhile.
    fn take(&self, thread: ThreadId, r#ref: &SecretRef) -> Result<Arc<Value>> {
        let mut keys = self.keys.lock();
        let Some(lent) = keys.get_mut(r#ref) else { return Err(gone()) };
        if lent.about.thread_id != thread {
            refuse!("This key belongs to another conversation.");
        }
        if lent.is_taken {
            refuse!("This key is good for one use, which has begun.");
        }
        lent.is_taken = lent.about.lifetime == Lifetime::Once;
        Ok(lent.value.clone())
    }

    fn check(&self, r#ref: &SecretRef, now: Time) -> Result<()> {
        self.keys.lock().get(r#ref).filter(|lent| !lent.is_over(now)).map(drop).ok_or_else(gone)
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
    Error::Refused(
        "This key is gone: it was used, its time was over, or it was taken back. Ask for it again with boite secret ask."
            .into(),
    )
}

async fn lend(ctx: Ctx, asked: UseParams) -> Result<Used> {
    let cwd = files::folder(ctx.app, asked.thread_id).await?;
    let value = ctx.app.secrets.take(asked.thread_id, &asked.r#ref)?;
    let loan = Loan { app: ctx.app, value, r#ref: asked.r#ref };
    Ok(match asked.r#use {
        Door::Write(asked) => {
            let (path, replaced) = uses::write(&cwd, asked, loan).await?;
            Used::Write { path: path.to_string_lossy().into(), replaced }
        }
        Door::Run(asked) if asked.r#as.is_none() || asked.check_args.is_some() => {
            return Err(Error::Invalid("secrets.use: run takes the variable `as`, and checks nothing".into()));
        }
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
        tx.execute("DELETE FROM secret_requests WHERE thread = ?1", [thread])?;
    }
    pastes::forget(tx, |place| place.is_sent_for(id));
    erase(tx, |lent| lent.turn == id && matches!(lent.about.lifetime, Lifetime::Once | Lifetime::Turn));
    Ok(())
}

/// A conversation goes away. Nothing that was lent to it stays.
pub fn conversation_over(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    cards::close_all(tx, CardStatus::Cancelled, "thread = ?1", [thread])?;
    pastes::forget(tx, |place| place.is_in(thread));
    erase(tx, |lent| lent.about.thread_id == thread);
    Ok(())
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
    app.write(|tx| cards::close_all(tx, CardStatus::Cancelled, "true", []))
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
            let about = held(own.clone(), RequestId::new(), thread, "KEY", lifetime, now);
            let lent =
                Lent { about, value: Arc::new(Value::new(typed).unwrap()), turn: TurnId::new(), is_taken: false };
            secrets.keys.lock().insert(own.clone(), lent);

            assert!(secrets.take(ThreadId::new(), &own).is_err(), "of another conversation");
            assert!(secrets.take(thread, &own).is_ok());
            assert_eq!(secrets.take(thread, &own).is_err(), lifetime == Lifetime::Once, "while it is used");
            let after = MINUTE * minutes.unwrap_or(60 * 24);
            assert!(secrets.check(&own, now + (after - Duration::from_millis(1))).is_ok(), "{lifetime:?}");
            assert_eq!(secrets.check(&own, now + after).is_err(), minutes.is_some(), "{lifetime:?}");
        }
    }
}
