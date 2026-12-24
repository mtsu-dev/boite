//! A child that is over is put away as done, so that a conversation does not keep every agent it ever started open:
//!
//! - one that was given a task, once its last turn is done and its parent read the result;
//! - the step of a workflow, once its run is done, unless its parent sent it back to work: it then goes as any other;
//! - a member of a council, once its council is over.
//!
//! One that was stopped or that failed stays, to go on. One put away comes [back] when its parent or its owner writes to
//! it. Nothing here waits: a transaction [looks](look) at the children it touched when it commits.

use super::{Given, ends::say_aloud, is_at_work};
use crate::{
    App, council, drafts,
    error::Result,
    letters,
    store::{Db, Document, Tx},
    threads, turns, workflows,
};
use api::{
    ThreadId,
    threads::{BackgroundWait, Thread},
    turns::{Turn, TurnStatus},
};

/// Puts a child away if it is over.
pub fn look(tx: &mut Tx, id: ThreadId) -> Result<()> {
    let is_there = |child: &Thread| child.parent_thread_id.is_some() && !child.archived;
    let Some(child) = tx.find::<Thread>(id)?.filter(is_there) else { return Ok(()) };
    say_aloud(tx, &child)?;
    if is_over(tx, &child)? { threads::finish(tx, &child) } else { Ok(()) }
}

fn is_over(db: &Tx, child: &Thread) -> Result<bool> {
    let expects = is_at_work(child)
        || child.background_work.is_some()
        || child.wake.is_some()
        || child.open_questions > 0
        || !child.pull_request_watches.is_empty();
    if expects || !turns::is_free(db, child.id)? || drafts::waits(db, child.id)? {
        return Ok(false);
    }
    let Given { step, council, pass, kept, .. } = Given::of(db, child.id)?;
    let last = turns::last_work(db, child.id)?;
    let is_kept = kept.is_some() && kept >= last.as_ref().and_then(|turn| turn.finished_at);
    // A letter that it has yet to read is more work.
    if pass || is_kept || letters::is_awaited(db, "reader", child.id)? {
        return Ok(false);
    }
    if let Some(council) = council {
        return council::is_over(db, council);
    }
    if let Some(step) = step
        && !workflows::was_sent_back(db, &step, last.as_ref())?
    {
        // A run that failed or was stopped may try the step again in its own conversation.
        return workflows::is_done(db, &step);
    }
    Ok(match last {
        Some(turn) => is_done(child, &turn) && was_told(db, child, &turn)?,
        None => false,
    })
}

fn is_done(child: &Thread, last: &Turn) -> bool {
    last.status == TurnStatus::Done && !matches!(child.background_wait, Some(BackgroundWait::Interrupted { .. }))
}

/// Whether its parent has read how a turn ended, and all else that it wrote.
fn was_told(db: &Db, child: &Thread, last: &Turn) -> Result<bool> {
    Ok(letters::find(db, &format!("result:{}", last.id))?.is_some() && !letters::is_awaited(db, "sender", child.id)?)
}

/// Its owner brought it back by hand: it stays until another turn of it ends.
pub fn keep(tx: &mut Tx, child: ThreadId) -> Result<()> {
    let given = Given { kept: Some(tx.now), ..Given::of(tx, child)? };
    given.put(tx, child)
}

/// Somebody writes to a child that was put away as done: it goes on, unless its parent was put away too. Says whether
/// it is back.
pub fn back(tx: &mut Tx, child: ThreadId) -> Result<bool> {
    let Some(thread) = tx.find::<Thread>(child)?.filter(|child| child.archived && child.done_at.is_some()) else {
        return Ok(false);
    };
    let Some(parent) = thread.parent_thread_id else { return Ok(false) };
    if tx.find::<Thread>(parent)?.is_none_or(|parent| parent.archived) {
        return Ok(false);
    }
    tx.edit(child, |child: &mut Thread| {
        (child.archived, child.archived_at, child.done_at) = (false, None, None);
    })?;
    Ok(true)
}

/// The last core may have left before it put some of them away, or have been one that kept them all. That can be
/// thousands to look at, and whoever changes anything waits for each change.
pub fn sweep(app: &'static App) -> Result<()> {
    let open = "SELECT id FROM threads WHERE parent IS NOT NULL AND NOT archived";
    let open = app.read(|view| view.all(open, [], |row| row.get::<_, ThreadId>(0)))?;
    open.chunks(50).try_for_each(|some| {
        app.write(|tx| {
            some.iter().for_each(|id| tx.look_at(*id));
            Ok(())
        })
    })
}
