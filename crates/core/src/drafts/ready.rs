//! A conversation made ready while its first message is still being written: its folder or its worktree is there by the
//! time the message is sent, and its [agent](prepared) has begun. Nobody sees it before that.
//!
//! Each connection has at most one, under a name it chose. Another selection replaces it, and it is taken away when the
//! person thinks better of it, leaves, or does nothing for a while. One that is not there any more costs nothing but
//! the time it would have saved: the conversation is made then.

use crate::{
    App,
    error::{Error, Result, log, refuse},
    hub::ClientId,
    router::Ctx,
    threads::{self, Place},
    token,
    turns::prepared,
    worktrees::{self, Hurry},
};
use api::{
    DONE, Done, ThreadId, Time,
    composer::{Prepared, ReleaseParams},
    projects::{Project, ProjectParams},
    threads::{CreateParams, Thread},
};
use futures_util::{FutureExt, future::join_all};
use parking_lot::Mutex;
use serde_json::json;
use std::{
    collections::{HashMap, VecDeque},
    mem::take,
    path::Path,
    sync::Arc,
    time::Duration,
};
use tokio::{
    sync::{Notify, OwnedMutexGuard},
    time::{sleep, timeout},
};

/// How long one waits to be sent. The clients count with it too.
const LIFETIME: Duration = Duration::from_secs(10 * 60);
/// How many of all connections may be there, with those that could not be taken away yet.
const MOST: usize = 32;
/// How many names a connection may take back before the oldest is forgotten.
const RELEASED: usize = 32;
/// How long an ending core takes these away. The next start does the rest.
const ENDING: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct Ready(Mutex<HashMap<ClientId, Desk>>);

/// What a connection prepared.
#[derive(Default)]
struct Desk {
    now: Option<One>,
    /// The one being made, and what to tell it once somebody waits for it.
    making: Option<(String, Arc<Notify>)>,
    /// The one somebody waits for, though it is not being made yet: until they have it, so are those before it.
    awaited: Option<String>,
    /// Names it took back, perhaps before what they stand for was made.
    released: VecDeque<String>,
    /// The last that was sent, for who asks twice.
    sent: Option<(String, String, ThreadId)>,
}

struct One {
    id: String,
    /// All that was chosen for it.
    choice: String,
    place: Place,
}

/// What a new conversation finds.
pub enum Claim {
    Nothing,
    /// What it asked for is there. Nobody else is given it, and the connection prepares nothing else, before the guard
    /// is gone.
    Ready(Place, OwnedMutexGuard<()>),
    /// The same was asked before, and made this one.
    Sent(ThreadId),
}

pub async fn prepare(ctx: Ctx, asked: CreateParams) -> Result<Prepared> {
    let Ctx { app, client, .. } = ctx;
    let (id, choice) = (named(asked.preparation_id.as_deref())?, choice(&asked)?);
    let _turn = app.creating.lock(turn(client)).await;
    if let Some(thread_id) = app.ready.desk(app, client, |desk| desk.known(&id, &choice))? {
        return Ok(Prepared { preparation_id: id, thread_id });
    }
    // Before anything that takes time: the message may be sent meanwhile.
    let sent = Arc::<Notify>::default();
    app.ready.desk(app, client, |desk| {
        desk.making = Some((id.clone(), sent.clone()));
        if desk.awaited.is_some() {
            sent.notify_one();
        }
        Ok(())
    })?;
    let project = threads::check(ctx, &asked, None).await?;
    if app.read(|view| threads::waiting(view))? >= MOST {
        refuse!(
            { "reason": "draft-preparation-capacity" },
            "draft preparation cleanup backlog is full; send can create a conversation normally"
        );
    }
    if let Some(before) = app.ready.desk(app, client, |desk| Ok(desk.now.take()))? {
        host::task::spawn(give_up(app, before.place));
    }
    let hurry: Hurry = Some(async move { sent.notified().await }.boxed());
    // A folder a person browses has a name of its own until the message gives the conversation a title.
    let title = asked.worktree.is_none().then(|| format!("Draft-{}", token::id::<6>("")));
    let asked = CreateParams { title, ..asked };
    let place = Place::make(app, &project, &asked, hurry).await?;
    let thread_id = place.thread;
    let thread = app.read(|view| threads::as_asked(view, app, Time::now(), (&asked, None), &place));
    if let Err(error) = thread.and_then(|thread| prepared::start(app, &thread)) {
        log!("{thread_id}: its agent starts with the first message: {error:?}");
    }
    let mut one = Some(One { id: id.clone(), choice, place });
    // The person may have taken it back, or left, while it was made.
    let kept = app.ready.desk(app, client, |desk| {
        desk.known(&id, "")?;
        desk.now = one.take();
        Ok(())
    });
    if let Some(One { place, .. }) = one {
        give_up(app, place).await;
    }
    kept?;
    let name = id.clone();
    host::task::spawn(async move {
        sleep(LIFETIME).await;
        take_back(app, client, name).await;
        // It was sent, and nothing was said in it since.
        prepared::discard(app, thread_id).await;
    });
    Ok(Prepared { preparation_id: id, thread_id })
}

/// A new conversation in a worktree of a project is on somebody's screen. Its remote is asked now, before a word is
/// written, for who pastes and sends at once.
pub async fn expect(Ctx { app, .. }: Ctx, ProjectParams { project_id }: ProjectParams) -> Result<Done> {
    let project = app.read(|view| view.get::<Project>(project_id))?;
    worktrees::expect(app, &project).await.map(|()| DONE)
}

pub async fn release(Ctx { app, client, .. }: Ctx, asked: ReleaseParams) -> Result<Done> {
    take_back(app, client, named(Some(&asked.preparation_id))?).await;
    Ok(DONE)
}

/// Gives what was prepared to the conversation that names it.
pub async fn claim(Ctx { app, client, .. }: Ctx, asked: &CreateParams) -> Result<Claim> {
    if asked.preparation_id.is_none() {
        return Ok(Claim::Nothing);
    }
    let (id, choice) = (named(asked.preparation_id.as_deref())?, choice(asked)?);
    // It may still be being made, or come after another one that is. Neither waits for its remote any more.
    if let Some(desk) =
        app.ready.0.lock().get_mut(&client).filter(|desk| desk.now.as_ref().is_none_or(|one| one.id != id))
        && let Some((made, sent)) = &desk.making
    {
        sent.notify_one();
        if *made != id {
            desk.awaited = Some(id.clone());
        }
    }
    let turn = app.creating.lock(turn(client)).await;
    let mut sent = None;
    let found = {
        let mut all = app.ready.0.lock();
        let Some(desk) = all.get_mut(&client) else { return Ok(Claim::Nothing) };
        desk.awaited.take_if(|awaited| *awaited == id);
        if desk.now.as_ref().is_some_and(|one| one.id == id && one.choice != choice) {
            refuse!(
                { "reason": "draft-preparation-mismatch" },
                "draft preparation does not match this conversation selection"
            );
        }
        let found = desk.now.take_if(|one| one.id == id);
        match (&found, &desk.sent) {
            (Some(one), _) => desk.sent = Some((id, choice, one.place.thread)),
            (None, Some((name, of, thread))) if (name, of) == (&id, &choice) => sent = Some(*thread),
            (None, _) => {}
        }
        found
    };
    let Some(One { place, .. }) = found else {
        // One that could not be made after all is asked for anew.
        let made = sent.map_or(Ok(None), |thread| app.read(|view| view.find::<Thread>(thread)))?;
        return Ok(made.map_or(Claim::Nothing, |thread| Claim::Sent(thread.id)));
    };
    if !Path::new(&place.cwd).is_dir() {
        give_up(app, place).await;
        refuse!(
            { "field": "cwd", "reason": "draft-preparation-expired" },
            "the prepared draft folder no longer exists"
        );
    }
    Ok(Claim::Ready(place, turn))
}

/// Takes one away, or sees to it that the one being made does not stay.
async fn take_back(app: &'static App, client: ClientId, id: String) {
    {
        let mut all = app.ready.0.lock();
        let Some(desk) = all.get_mut(&client) else { return };
        if desk.released.len() >= RELEASED {
            desk.released.pop_front();
        }
        desk.released.push_back(id.clone());
    }
    let _turn = app.creating.lock(turn(client)).await;
    let one = app.ready.0.lock().get_mut(&client).and_then(|desk| desk.now.take_if(|one| one.id == id));
    if let Some(One { place, .. }) = one {
        give_up(app, place).await;
    }
}

/// Nobody will work there.
pub async fn give_up(app: &'static App, place: Place) {
    // Its folder cannot go under it everywhere.
    prepared::discard(app, place.thread).await;
    place.give_up(app).await;
}

/// A connection is over, and what it prepared with it.
pub fn forget(app: &'static App, client: ClientId) {
    let desk = app.ready.0.lock().remove(&client);
    if let Some(One { place, .. }) = desk.and_then(|desk| desk.now) {
        host::task::spawn(give_up(app, place));
    }
}

/// The core ends, and all of them with it. No other is made from here on.
pub async fn close(app: &'static App) {
    let all = take(&mut *app.ready.0.lock());
    let all = all.into_values().filter_map(|desk| desk.now).map(|one| give_up(app, one.place));
    let _ = timeout(ENDING, join_all(all)).await;
}

impl Ready {
    /// What a connection has, unless it is over or the core is.
    fn desk<T>(&self, app: &App, client: ClientId, look: impl FnOnce(&mut Desk) -> Result<T>) -> Result<T> {
        let mut all = self.0.lock();
        if app.ending.borrow().is_some() || !app.hub.lock().knows(client) {
            return Err(expired());
        }
        look(all.entry(client).or_default())
    }
}

impl Desk {
    /// The conversation a name stands for already.
    fn known(&self, id: &str, choice: &str) -> Result<Option<ThreadId>> {
        if self.released.iter().any(|released| released == id) {
            return Err(expired());
        }
        let Some(one) = self.now.as_ref().filter(|one| one.id == id) else { return Ok(None) };
        if one.choice != choice {
            refuse!("preparationId was already used for another selection");
        }
        Ok(Some(one.place.thread))
    }
}

fn expired() -> Error {
    let why = json!({ "reason": "draft-preparation-expired" });
    Error::Because("draft preparation was released".into(), why)
}

fn turn(client: ClientId) -> String {
    format!("ready/{client}")
}

fn named(id: Option<&str>) -> Result<String> {
    let is_safe = |id: &&str| {
        (8..=128).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    };
    let id = id.filter(is_safe);
    id.map(Into::into).ok_or_else(|| Error::Invalid("preparationId: expected 8 to 128 URL-safe characters".into()))
}

/// What has to be the same when it is sent. The title comes from the message.
fn choice(asked: &CreateParams) -> Result<String> {
    let choice = CreateParams {
        title: None,
        permission_mode: Some(asked.permission_mode.unwrap_or_default()),
        preparation_id: None,
        client_request_id: None,
        subscribe: false,
        ..asked.clone()
    };
    Ok(serde_json::to_string(&choice)?)
}
