//! What was put away for long leaves: a conversation that is done goes to the trash, one that was deleted goes for good,
//! and an archived one loses what its turns changed.
//!
//! No one asked for it, so no one waits for it. It is looked for every hour, on a thread of its own, and goes one
//! conversation a change, after which the journal is left to others for as long as that took. What was said in one can
//! be hundreds of megabytes: the conversation leaves first, and that goes after it, a piece at a time. Until all of it
//! is gone the journal says so, for the core after one that stops in between.

use super::away::{delete, erase};
use crate::{
    App, agent, checkpoints,
    error::{Result, log},
    messages,
    settings::{settings, storage},
    store::{Db, Document, Tx},
    timers::{self, Timer},
    transcripts::{self, Owned},
    usage,
};
use api::{ThreadId, Time, threads::Removed, trash::DeletionsUpdated};
use parking_lot::Mutex;
use rusqlite::ToSql;
use serde::{Deserialize, Serialize};
use std::time::Duration;

pub(super) const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const LOOK: Duration = Duration::from_secs(60 * 60);
/// How many turns are forgotten in one change.
const TURNS: i64 = 200;

/// A conversation that is gone, whose words are not yet, with the sessions its agents had for it.
#[derive(Default, Serialize, Deserialize)]
pub(super) struct Leaving(Vec<Owned>);

impl Document for Leaving {
    const NAME: &'static str = "leaving";
    type Id = ThreadId;
}

/// A copy on its way in, a piece at a time. It is [leaving](Leaving) until the change that makes it a conversation, so
/// that nothing stays of one that a core ends before that, or that fails.
pub(super) struct Coming(ThreadId);

/// Stands beside [`Leaving`] for a copy that has yet to arrive. What it was copied from has its turns: here they count
/// for nothing.
#[derive(Default, Serialize, Deserialize)]
struct Unborn(bool);

impl Document for Unborn {
    const NAME: &'static str = "unborn";
    type Id = ThreadId;
}

/// Those that this core is making, which are not to be taken out.
static COMING: Mutex<Vec<ThreadId>> = Mutex::new(vec![]);

impl Coming {
    pub fn new(tx: &mut Tx, id: ThreadId) -> Result<Self> {
        COMING.lock().push(id);
        let coming = Self(id);
        Leaving::default().put(tx, id)?;
        Unborn(true).put(tx, id)?;
        watch(tx).map(|()| coming)
    }

    /// From this change on it is a conversation like any other. Until that is in the journal it is still coming, or it
    /// would be taken out as what a fork that failed left.
    pub fn arrive(self, tx: &mut Tx) -> Result<()> {
        Leaving::forget(tx, self.0)?;
        Unborn::forget(tx, self.0)?;
        tx.then(move |_| drop(self));
        Ok(())
    }
}

impl Drop for Coming {
    fn drop(&mut self) {
        COMING.lock().retain(|id| *id != self.0);
    }
}

#[derive(Clone, Copy)]
enum Old {
    Done,
    Deleted,
    Archived,
}

impl Old {
    /// Those whose time has come, or only `one` if its has. The settings count in days, and 0 is never. An archived one
    /// keeps what its turns changed a week.
    fn due(self, app: &App, db: &Db, one: Option<ThreadId>) -> Result<Vec<ThreadId>> {
        let settings = settings(db)?;
        // Which files of an agent another conversation goes on from is known once all of them are here.
        let keeps = !app.coming.is_empty();
        // One is found by its id. Of all of them, only those that kept something are opened.
        let by = if one.is_some() { "" } else { "INDEXED BY threads_placed" };
        let archived = format!(
            "threads {by} WHERE archived AND id IN (SELECT thread FROM checkpoints)
                AND coalesce(data ->> 'doneAt', data ->> 'archivedAt', data ->> 'updatedAt')"
        );
        let (days, rows) = match self {
            Self::Done => (
                settings.thread_done_retention_days.0,
                "threads WHERE done > 0 AND parent IS NULL AND data ->> 'agentSessionId' IS NULL AND done",
            ),
            Self::Deleted if keeps => return Ok(vec![]),
            Self::Deleted => (settings.thread_deletion_retention_days.0, "trash WHERE at"),
            Self::Archived => (7, archived.as_str()),
        };
        if days == 0 {
            return Ok(vec![]);
        }
        let since = Time::now() - DAY * days;
        let is_early = storage::turned(db)? > since;
        if !matches!(self, Self::Archived) && db.has_lost() || matches!(self, Self::Deleted) && is_early {
            return Ok(vec![]);
        }
        let which = if one.is_some() { " AND id = ?2" } else { "" };
        let params: [&dyn ToSql; 2] = [&since, &one];
        let params = &params[..1 + usize::from(one.is_some())];
        db.all(&format!("SELECT id FROM {rows} <= ?1{which}"), params, |row| row.get(0))
    }

    /// Has each of them leave in a change of its own, unless something became of it meanwhile. Gives those that did.
    fn leave(self, app: &'static App, leave: fn(&mut Tx, ThreadId) -> Result<bool>) -> Result<usize> {
        let mut left = 0;
        for id in app.read(|view| self.due(app, view, None))? {
            let gone = step(app, |tx| Ok(!self.due(app, tx, Some(id))?.is_empty() && leave(tx, id)?));
            left += usize::from(gone.unwrap_or_default());
        }
        Ok(left)
    }
}

/// Something was put away or said, and its time will come.
pub fn watch(tx: &mut Tx) -> Result<()> {
    let at = tx.now + LOOK;
    timers::set_first(tx, &Timer::Tidy, at)
}

/// Something may be old already: it was away meanwhile, or the settings are others.
pub fn hasten(tx: &mut Tx) -> Result<()> {
    let now = tx.now;
    timers::set(tx, &Timer::Tidy, now)
}

pub fn due(tx: &mut Tx) -> Result<()> {
    watch(tx)?;
    tx.then(|app| {
        host::task::spawn(async move {
            // An update that fails takes back what it changed, but not the files that it erased.
            app.store.kept().await;
            host::task::spawn_blocking(move || look(app));
        });
    });
    Ok(())
}

fn look(app: &'static App) {
    if let Err(error) = tidy(app) {
        log!("threads: what was put away long ago stays an hour more: {error:?}");
    }
    if let Err(error) = messages::fade(app) {
        log!("messages: what nobody reads any more stays an hour more: {error:?}");
    }
}

/// Looks now, and says how many went for good.
pub fn tidy(app: &'static App) -> Result<usize> {
    static ALONE: Mutex<()> = Mutex::new(());
    let _alone = ALONE.lock();
    Old::Done.leave(app, |tx, id| {
        let is_held = agent::held(tx, &tx.get(id)?)?.is_some();
        if is_held { Ok(false) } else { delete(tx, id).map(|()| true) }
    })?;
    Old::Archived.leave(app, |tx, id| checkpoints::forget(tx, id).map(|()| true))?;
    let left = Old::Deleted.leave(app, |tx, id| {
        let sessions = transcripts::named(tx, "thread = ?1", [id])?;
        take_out(tx, id, sessions).map(|()| true)
    })?;
    let mut gone = {
        // Held until the journal is read, or one that comes in between would be both there and no longer coming.
        let coming = COMING.lock();
        let mut gone = app.read(|view| Leaving::ids(view))?;
        gone.retain(|id| !coming.contains(id));
        gone
    };
    gone.retain(|&id| {
        loop {
            match step(app, |tx| forget_some(tx, id)) {
                Some(true) => {}
                over => break over.is_some(),
            }
        }
    });
    let sessions = app.read(|view| gone.iter().map(|id| Ok(Leaving::of(view, *id)?.0)).collect::<Result<Vec<_>>>())?;
    transcripts::gone(app, &gone, &sessions.into_iter().flatten().collect())?;
    for id in gone {
        step(app, |tx| Leaving::forget(tx, id));
    }
    Ok(left)
}

/// One that fails is told, and what it was for is found again at the next look, as is what is left when the core ends.
fn step<T>(app: &'static App, change: impl FnOnce(&mut Tx) -> Result<T>) -> Option<T> {
    let done = app.write_aside(change)?;
    done.inspect_err(|error| log!("threads: one that was put away long ago stays an hour more: {error:?}")).ok()
}

/// Nobody can ask any more for what a rewind took `out_of` a conversation, and holds under `id`. What it used counts there
/// from now on, and its words go: at once, if nobody else may know of them.
pub fn forget_words(tx: &mut Tx, id: ThreadId, out_of: ThreadId, now: bool) -> Result<()> {
    while usage::keep(tx, id, Some(out_of), TURNS)? > 0 {}
    if now {
        while forget_some(tx, id)? {}
        return Ok(());
    }
    Leaving::default().put(tx, id)?;
    hasten(tx)
}

/// Whether what stands under this name is on its way out, a piece at a time.
pub fn is_leaving(db: &Db, thread: ThreadId) -> Result<bool> {
    Leaving::is_there(db, thread)
}

fn take_out(tx: &mut Tx, thread: ThreadId, sessions: Vec<Owned>) -> Result<()> {
    erase(tx, thread)?;
    Leaving(sessions).put(tx, thread)?;
    tx.execute("DELETE FROM trash WHERE id = ?1", [thread])?;
    tx.then(move |app| app.coming.forget(thread));
    tx.emit(&Removed { thread_id: thread, undoable: None });
    tx.emit(&DeletionsUpdated {});
    Ok(())
}

/// Takes away some of what was said in one that is gone. Says whether there may be more.
fn forget_some(tx: &mut Tx, thread: ThreadId) -> Result<bool> {
    if Unborn::is_there(tx, thread)? {
        usage::forget(tx, thread)?;
        return Unborn::forget(tx, thread).map(|()| true);
    }
    if messages::remove_some(tx, thread)? || usage::keep(tx, thread, None, TURNS)? > 0 {
        return Ok(true);
    }
    messages::remove_all(tx, thread).map(|()| false)
}
