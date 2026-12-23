//! An agent that is ready before anybody asks it something: the one of a conversation that is on a screen.
//!
//! An agent takes seconds to start, and a person would wait for them after their first prompt. One that is ready has
//! opened its conversation, and only that: what it says of itself is kept [with that prompt](super::run::Run::takes_up).

use super::{active, compact, session};
use crate::{
    App,
    error::{Result, log},
    hub::ClientId,
    moves,
    providers::updates,
    store::{Db, Tx},
    threads,
};
use api::{
    ThreadId,
    accounts::Account,
    threads::{Thread, ThreadStatus},
};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    time::Duration,
};
use tokio::time::sleep;

/// How long a conversation stays on a screen before its agent starts. Whoever goes through ten of them starts none.
const DWELL: Duration = Duration::from_secs(1);
/// How long the agent of a conversation that left the screens is kept, for whoever comes back.
pub const GRACE: Duration = Duration::from_secs(30);

/// What an agent is made ready for: the selection and the generation of its conversation.
type For = (u64, u64);

/// Where a client has something written that was not sent.
#[derive(Default)]
pub struct Unsent {
    pub threads: HashSet<String>,
    /// It cannot tell where.
    pub is_anywhere: bool,
}

#[derive(Default)]
pub struct Ahead {
    shown: HashMap<ClientId, ThreadId>,
    unsent: HashMap<ClientId, Unsent>,
    /// Those that stayed on a screen, and what their agent was last made ready for. One that fails is not tried again.
    ready: HashMap<ThreadId, Option<For>>,
    asked: HashSet<ThreadId>,
}

impl Ahead {
    pub fn shows(&self, thread: ThreadId) -> bool {
        self.shown.values().any(|shown| *shown == thread)
    }

    /// Whether an agent is to be made ready, without taking the word for it.
    pub fn asks(&self, thread: ThreadId) -> bool {
        self.asked.contains(&thread)
    }

    pub fn take(&mut self, thread: ThreadId) -> bool {
        self.asked.remove(&thread)
    }

    pub fn ask(&mut self, thread: ThreadId) {
        self.asked.insert(thread);
    }
}

/// A client shows a conversation, or none any more. One that a person writes in is not left to wait.
pub fn show(app: &'static App, client: ClientId, thread: Option<ThreadId>, unsent: Unsent) {
    let is_writing = thread.is_some_and(|thread| unsent.threads.contains(&thread.to_string()));
    let mut ahead = app.ahead.lock();
    if unsent.is_anywhere || !unsent.threads.is_empty() {
        ahead.unsent.insert(client, unsent);
    } else {
        ahead.unsent.remove(&client);
    }
    let before = match thread {
        Some(thread) => ahead.shown.insert(client, thread),
        None => ahead.shown.remove(&client),
    };
    let left = before.filter(|before| thread != Some(*before) && !ahead.shows(*before));
    if let Some(left) = left {
        ahead.ready.remove(&left);
        ahead.asked.remove(&left);
    }
    drop(ahead);
    if let Some(left) = left {
        session::ring(app, left);
    }
    let Some(thread) = thread else { return };
    if before == Some(thread) && !is_writing {
        return;
    }
    if before != Some(thread) {
        compact::shown(app, thread);
    }
    // One that is there already stays, and is made ready for what was chosen since.
    if session::ring(app, thread) || is_writing {
        return make_ready(app, thread);
    }
    tokio::spawn(async move {
        sleep(DWELL).await;
        if app.ahead.lock().shown.get(&client) == Some(&thread) {
            make_ready(app, thread);
        }
    });
}

/// Whether a person may be writing in a conversation, or in one that leaves with it. None is put away under their hands.
pub fn is_written_in(tx: &Tx, thread: ThreadId) -> Result<bool> {
    let all: Vec<_> = threads::family(tx, thread)?.iter().map(ToString::to_string).collect();
    let is_there = |unsent: &Unsent| unsent.is_anywhere || all.iter().any(|id| unsent.threads.contains(id));
    Ok(tx.app.ahead.lock().unsent.values().any(is_there))
}

/// A conversation on a screen changed: its agent may have to be another one, or none.
pub fn changed(tx: &mut Tx, thread: &Thread) {
    if thread.archived {
        return session::review(tx, thread.id);
    }
    let rests = matches!(thread.status, ThreadStatus::Idle | ThreadStatus::Error);
    let known = tx.app.ahead.lock().ready.get(&thread.id).copied();
    if rests && known.is_some_and(|known| known != Some(wanted(thread))) {
        let thread = thread.id;
        tx.then(move |app| make_ready(app, thread));
    }
}

fn wanted(thread: &Thread) -> For {
    (thread.selection_version, thread.session_generation)
}

fn make_ready(app: &'static App, thread: ThreadId) {
    let wanted = app.read(|view| {
        let about = view.find::<Thread>(thread)?;
        Ok(if can_start(app, view, about.as_ref())? { about.as_ref().map(wanted) } else { None })
    });
    let wanted = wanted.unwrap_or_else(|error| {
        log!("{thread}: its agent could not be made ready: {error:?}");
        None
    });
    let mut ahead = app.ahead.lock();
    if !ahead.shows(thread) || ahead.ready.insert(thread, wanted).flatten() == wanted || wanted.is_none() {
        return;
    }
    ahead.ask(thread);
    drop(ahead);
    session::wake(app, thread);
}

/// Whether an agent could work in a conversation now, and nothing says that it should not start.
fn can_start(app: &App, db: &Db, thread: Option<&Thread>) -> Result<bool> {
    let Some(thread) = thread else { return Ok(false) };
    let is_put_away = thread.archived || thread.council_id.is_some() || thread.worktree_removed.is_some();
    // The next one is told all of it again, with its prompt.
    let is_only_told = thread.is_private() && thread.session_id.is_some();
    if is_put_away || is_only_told || moves::is_held(db, thread.id)? || !Path::new(&thread.cwd).is_dir() {
        return Ok(false);
    }
    let provider = app.providers.get(&thread.provider_id);
    let starts = provider.is_ok_and(|provider| provider.runnable().is_ok_and(|(protocol, _)| protocol.starts_ahead()));
    let is_held = app.update.is_near() || updates::is_held(app, &thread.provider_id);
    Ok(starts && !is_held && db.find::<Account>(thread.account_id)?.is_some() && active(db, thread.id)?.is_empty())
}
