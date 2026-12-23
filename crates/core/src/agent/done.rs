//! An agent puts its own conversation in Done, usually because the user asked it to or because its pull requests are
//! merged. Done never lands on a turn, and never hides an answer that nobody has read.

use crate::{
    drafts,
    error::{Error, Result, refuse},
    moves,
    store::{Db, Document, Tx},
    team,
    threads::{self, archive},
    turns, workflows,
};
use api::{
    ThreadId,
    agent::{FinishParams, Finished, Leaves},
    threads::{ArchiveParams, Thread},
};
use serde::{Deserialize, Serialize};

const QUEUED: &str = "the user wrote a message that waits to be sent";

/// What was asked in a turn that still runs: the document `done/<conversation>`.
#[derive(Clone, Copy, Serialize, Deserialize)]
struct Asked {
    now: bool,
}

impl Document for Option<Asked> {
    const NAME: &str = "done";
    type Id = ThreadId;
}

pub fn done(tx: &mut Tx, FinishParams { thread_id, now }: FinishParams) -> Result<Finished> {
    let (thread, now) = (tx.get::<Thread>(thread_id)?, now == Some(true));
    if team::is_child(tx, &thread)? {
        refuse!({ "field": "threadId", "expected": "a top-level thread" }, "a sub-thread is put away with its parent once its work is delivered");
    }
    if thread.agent_session_id.is_some() {
        refuse!({ "field": "threadId", "expected": "a conversation thread" }, "a mochi's thread stays open");
    }
    if thread.archived {
        refuse!({ "field": "threadId", "expected": "a thread that is not archived" }, "this thread is already archived");
    }
    let when = if turns::is_free(tx, thread_id)? {
        if let Some(reason) = held(tx, &thread)? {
            refuse!("{reason}");
        }
        leave(tx, &thread, now)?
    } else {
        // One that said not to wait for the user still means it.
        let before = Option::<Asked>::of(tx, thread_id)?.is_some_and(|asked| asked.now);
        Some(Asked { now: now || before }).put(tx, thread_id)?;
        Leaves::TurnEnd
    };
    Ok(Finished { thread_id, when })
}

/// A turn is over: its conversation goes if its agent asked for that and nothing holds it. What its person wrote
/// meanwhile may have [begun](crate::drafts) the next one by now.
pub fn ended(tx: &mut Tx, id: ThreadId, is_followed: bool) -> Result<()> {
    let Some(Asked { now }) = Option::<Asked>::of(tx, id)? else { return Ok(()) };
    Option::<Asked>::forget(tx, id)?;
    let thread = tx.get::<Thread>(id)?;
    if thread.archived {
        return Ok(());
    }
    if is_followed {
        return stays(tx, id, QUEUED);
    }
    match held(tx, &thread)? {
        Some(reason) => stays(tx, id, &reason),
        None => leave(tx, &thread, now).map(drop),
    }
}

/// The user has read a conversation, which may be all that its agent waited for.
pub fn read(tx: &mut Tx, id: ThreadId) -> Result<()> {
    let thread = tx.get::<Thread>(id)?;
    if thread.archived || thread.agent_done_at.is_none() {
        return Ok(());
    }
    match held(tx, &thread)? {
        Some(reason) => {
            tx.edit(id, |thread: &mut Thread| thread.agent_done_at = None)?;
            stays(tx, id, &reason)
        }
        None => leave(tx, &thread, false).map(drop),
    }
}

fn leave(tx: &mut Tx, thread: &Thread, now: bool) -> Result<Leaves> {
    if thread.unread && !now {
        let at = tx.now;
        tx.edit(thread.id, |thread: &mut Thread| thread.agent_done_at = Some(at))?;
        return Ok(Leaves::Read);
    }
    turns::note(tx, thread.id, "Put in Done by its agent.".to_string().into())?;
    archive(tx, ArchiveParams { thread_id: thread.id, archived: Some(true), only_if_idle: true })?;
    Ok(Leaves::Done)
}

fn stays(tx: &mut Tx, id: ThreadId, reason: &str) -> Result<()> {
    turns::note(tx, id, format!("The agent asked to put this thread in Done; it stays open: {reason}").into())
}

/// What still goes on in a conversation or in one it started, as a sentence.
pub fn held(db: &Tx, thread: &Thread) -> Result<Option<String>> {
    if moves::is_locked(thread) {
        return Ok(Some("it is moving to another machine".into()));
    }
    if drafts::waits(db, thread.id)? {
        return Ok(Some(QUEUED.into()));
    }
    // A client lets go of it with the conversation, and nobody watches this one leave.
    if db.app.hub.lock().is_written_in(thread.id) {
        return Ok(Some("the user has unsent input open on a device".into()));
    }
    for id in threads::family(db, thread.id)? {
        let other = db.get::<Thread>(id)?;
        match threads::refuse_at_work(db, thread.id, &other) {
            Err(Error::Because(reason, _)) => return Ok(Some(reason)),
            told => told?,
        }
    }
    Ok(None)
}

pub fn goes_on(db: &Tx, thread: &Thread) -> Result<Option<&'static str>> {
    let works = works_on(db, thread)?;
    let waits = "a permission or question is still waiting for an answer";
    Ok(if works.is_none() && waits_for_answer(db, thread.id)? { Some(waits) } else { works })
}

/// The same, where a question may stay without its answer.
pub fn works_on(db: &Tx, thread: &Thread) -> Result<Option<&'static str>> {
    Ok(if threads::is_busy(db, thread.id)? {
        Some("a turn is still running")
    } else if thread.background_work.is_some() {
        Some("background work is still running")
    } else if workflows::is_at_work(db, thread.id)? {
        Some("a workflow is still running")
    } else if db.app.asides.lock().contains_key(&thread.id) {
        Some("a side question is still open")
    } else {
        None
    })
}

fn waits_for_answer(db: &Db, thread: ThreadId) -> Result<bool> {
    let asked = "SELECT 1 FROM questions WHERE thread = ?1 UNION ALL SELECT 1 FROM permissions WHERE thread = ?1";
    Ok(db.one::<i64>(asked, [thread])?.is_some())
}
