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
    worktrees,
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

#[derive(Default)]
pub struct Ahead {
    shown: HashMap<ClientId, ThreadId>,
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
pub fn show(app: &'static App, client: ClientId, thread: Option<ThreadId>, is_writing: bool) {
    let mut ahead = app.ahead.lock();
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
    // One that is without its words waits until it [has them](came).
    if before == Some(thread) && !is_writing || app.coming.is_left(thread) {
        return;
    }
    if before != Some(thread) {
        compact::shown(app, thread);
    }
    // One that is there already stays, and is made ready for what was chosen since.
    if session::ring(app, thread) || is_writing {
        return make_ready(app, thread);
    }
    host::task::spawn(async move {
        sleep(DWELL).await;
        if app.ahead.lock().shown.get(&client) == Some(&thread) {
            make_ready(app, thread);
        }
    });
}

/// What was said in a conversation is here, and whatever was left of its agent is over: it is made ready for whoever has
/// it on a screen. One that left the trash meanwhile comes in once more, and waits for that.
pub fn came(app: &'static App, thread: ThreadId) {
    if !app.coming.is_left(thread) && app.ahead.lock().shows(thread) {
        compact::shown(app, thread);
        make_ready(app, thread);
    }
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
        // Its agent may have [gone](goes) by then.
        tx.then(move |app| {
            if app.ahead.lock().ready.contains_key(&thread) {
                make_ready(app, thread);
            }
        });
    }
}

/// The agent of a conversation goes, as its person wanted, and none comes that was asked for before, but for a prompt
/// that waits. Another one is made ready once they write again, or now when they already did.
pub fn goes(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let is_over = active(tx, thread)?.is_empty();
    tx.then(move |app| {
        let mut ahead = app.ahead.lock();
        ahead.ready.remove(&thread);
        if is_over {
            ahead.take(thread);
        }
        drop(ahead);
        if app.hub.lock().is_written_in(thread) {
            make_ready(app, thread);
        }
    });
    Ok(())
}

fn wanted(thread: &Thread) -> For {
    (thread.selection_version, thread.session_generation)
}

/// The agent of a turn starts while its files are copied. The prompt [waits](super::prepare) for both.
pub fn expect(app: &'static App, thread: ThreadId) {
    let starts = app.read(|view| can_start(app, view, view.find(thread)?.as_ref()));
    // It may have been stopped since. A stop that comes after this change takes the word [back](goes).
    let asks = starts.and_then(|starts| {
        app.write(|tx| {
            let asks = starts && !active(tx, thread)?.is_empty();
            if asks {
                app.ahead.lock().ask(thread);
            }
            Ok(asks)
        })
    });
    match asks {
        Ok(true) => session::wake(app, thread),
        Ok(false) => {}
        Err(error) => log!("{thread}: its agent waits for the prompt: {error:?}"),
    }
}

/// Takes the word that an agent is to be made ready, for a conversation on a screen or a turn that is still to have it.
/// One that was stopped as another agent left needs none, nor does a screen since its person stopped what was there.
pub fn is_due(app: &App, db: &Db, thread: ThreadId, is_stopped: bool) -> Result<bool> {
    let (is_asked, is_shown) = {
        let mut ahead = app.ahead.lock();
        (ahead.take(thread), ahead.shows(thread))
    };
    Ok(is_asked && (is_shown && !is_stopped || !active(db, thread)?.is_empty()))
}

fn make_ready(app: &'static App, thread: ThreadId) {
    let wanted = app.read(|view| {
        let about = view.find::<Thread>(thread)?;
        let starts = can_start(app, view, about.as_ref())? && active(view, thread)?.is_empty();
        Ok(if starts { about.as_ref().map(wanted) } else { None })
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
    if is_put_away || is_only_told || moves::is_held(db, thread.id)? {
        return Ok(false);
    }
    let folder = Path::new(&thread.cwd);
    // Its next prompt has git put the rest there first, or waits for the git that does.
    if !folder.is_dir() || worktrees::is_part(folder) {
        return Ok(false);
    }
    let provider = app.providers.get(&thread.provider_id);
    let starts = provider.is_ok_and(|provider| provider.runnable().is_ok_and(|(protocol, _)| protocol.starts_ahead()));
    let is_held = app.update.is_near() || updates::is_held(app, &thread.provider_id);
    Ok(starts && !is_held && db.find::<Account>(thread.account_id)?.is_some())
}
