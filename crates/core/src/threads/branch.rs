//! Going back in a conversation, and going on from a point of it in another one.
//!
//! The agent has to know what the person sees and nothing else. Where a turn left a [`Checkpoint`] and its agent can go
//! back to one, its own conversation resumes there. Otherwise it starts another, and the next prompt
//! [tells it](messages::prompt) what was said.

use super::{refuse_busy, row, whole};
use crate::{
    error::{Error, Result, refuse},
    messages,
    store::{Db, Tx},
    turns,
};
use agents::{Prompt, Protocol};
use api::{
    Json, MessageId, ThreadId,
    branches::{
        Checkpoint, Files, ForkOrigin, ForkParams, Memory, PointParams, Restored, RewindParams, Rewound, Truncated,
        Unrewound,
    },
    messages::{Head, MessageState, Role},
    threads::{Context, Created, Thread, ThreadStatus},
    turns::Turn,
};
use serde::{Deserialize, Serialize};

/// What a rewind took out, for as long as it can be put back. Its messages and turns are in the journal, under the name
/// of a conversation that does not exist.
#[derive(Default, Serialize, Deserialize)]
struct Rewind(Option<Held>);

#[derive(Serialize, Deserialize)]
struct Held {
    under: ThreadId,
    first: MessageId,
    session_id: Option<String>,
    session_resume_at: Option<String>,
    context: Option<Context>,
    /// Of the conversation once cut. It has changed since if this has.
    generation: u64,
}

fn held(thread: ThreadId) -> String {
    format!("rewound/{thread}")
}

pub fn rewind(tx: &mut Tx, RewindParams { point, keep }: RewindParams) -> Result<Rewound> {
    let PointParams { thread_id, message_id } = point;
    let thread = tx.get::<Thread>(thread_id)?;
    if thread.archived {
        refuse!("This conversation is archived. Bring it back to write in it.");
    }
    refuse_busy(tx, &thread)?;
    let (seq, head) = find(tx, point)?;
    if head.role != Role::User {
        refuse!("Only a message you sent can be edited.");
    }
    let Prompt { text: prompt, attachments } = messages::said(tx, seq)?;
    let checkpoint = checkpoint(tx, &thread, seq)?;
    let session = if checkpoint.is_some() { Memory::Native } else { Memory::Seeded };

    forget(tx, thread_id)?;
    let under = ThreadId::new();
    messages::move_from(tx, thread_id, seq, under)?;
    let generation = go_on(tx, thread_id, checkpoint.unzip(), None)?;
    let Thread { session_id, session_resume_at, context, .. } = thread;
    let out = Held { under, first: message_id, session_id, session_resume_at, context, generation };
    tx.put_document(&held(thread_id), &Rewind(Some(out)))?;
    if !keep {
        forget(tx, thread_id)?;
    }
    tx.emit(&Truncated(point));
    Ok(Rewound { thread: whole(tx, thread_id)?, prompt, attachments, preview_references: vec![], session })
}

pub fn unrewind(tx: &mut Tx, point: PointParams) -> Result<Unrewound> {
    let PointParams { thread_id, message_id } = point;
    let thread = tx.get::<Thread>(thread_id)?;
    refuse_busy(tx, &thread)?;
    let kept = tx.document::<Rewind>(&held(thread_id))?.0;
    let Some(kept) = kept.filter(|kept| kept.first == message_id && kept.generation == thread.session_generation)
    else {
        refuse!("These messages can no longer be put back: the conversation has changed since.");
    };
    messages::move_from(tx, kept.under, 0, thread_id)?;
    go_on(tx, thread_id, (kept.session_id, kept.session_resume_at), kept.context)?;
    tx.execute("DELETE FROM documents WHERE id = ?1", [held(thread_id)])?;
    tx.emit(&Restored(point));
    Ok(Unrewound { thread: whole(tx, thread_id)?, files: Files { status: "unchanged".into(), count: 0 } })
}

/// Has the next prompt go on from `session`, or from what it is told when there is none. An agent that knows more leaves.
fn go_on(
    tx: &mut Tx,
    id: ThreadId,
    session: (Option<String>, Option<String>),
    context: Option<Context>,
) -> Result<u64> {
    let now = tx.now;
    let thread = tx.edit(id, |thread: &mut Thread| {
        (thread.session_id, thread.session_resume_at) = session;
        thread.session_generation += 1;
        thread.context = context;
        thread.status = ThreadStatus::Idle;
        (thread.retry, thread.recovery, thread.wake) = (None, None, None);
        thread.updated_at = now;
    })?;
    turns::review(tx, id);
    Ok(thread.session_generation)
}

/// What the last rewind took out will not come back: something else is said, or the conversation goes.
pub fn forget(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    if let Some(Held { under, .. }) = tx.document::<Rewind>(&held(thread))?.0 {
        messages::remove_all(tx, under)?;
        tx.execute("DELETE FROM documents WHERE id = ?1", [held(thread)])?;
    }
    Ok(())
}

pub fn fork(tx: &mut Tx, ForkParams { point, worktree }: ForkParams) -> Result<Json<Thread>> {
    if worktree {
        refuse!("This version of Boite cannot fork into a worktree yet. Fork in the same folder instead.");
    }
    let source = tx.get::<Thread>(point.thread_id)?;
    let (seq, head) = find(tx, point)?;
    if head.state == MessageState::Streaming {
        refuse!("This message is still being written. Fork once it is complete.");
    }
    let checkpoint = checkpoint(tx, &source, seq + 1)?;
    let mode = if checkpoint.is_some() { Memory::Native } else { Memory::Seeded };
    let (session_id, session_resume_at) = checkpoint.unzip();
    let thread = Thread {
        id: ThreadId::new(),
        parent_thread_id: None,
        fork_origin: Some(ForkOrigin {
            thread_id: source.id,
            message_id: Some(head.id),
            turn_id: Some(head.turn_id),
            mode,
        }),
        title: format!("{} (fork)", source.title),
        session_id,
        session_resume_at,
        session_generation: 0,
        selection_version: 0,
        status: ThreadStatus::Idle,
        running_since: None,
        context: None,
        open_questions: 0,
        unread: false,
        archived: false,
        archived_at: None,
        done_at: None,
        pinned: false,
        snoozed_until: None,
        wake: None,
        retry: None,
        recovery: None,
        background_work: None,
        created_at: tx.now,
        updated_at: tx.now,
        ..source
    };
    tx.put(&thread)?;
    messages::copy_through(tx, point.thread_id, seq, thread.id)?;
    let row = row(tx, &thread)?;
    tx.emit(&Created(row.clone()));
    Ok(row)
}

/// The place of a message in the journal, and what it is.
fn find(db: &Db, PointParams { thread_id, message_id }: PointParams) -> Result<(i64, Head)> {
    let sql = "SELECT seq FROM messages WHERE id = ?1 AND thread = ?2";
    let seq = db.one::<i64>(sql, (message_id, thread_id))?.ok_or_else(|| Error::missing("message", message_id))?;
    Ok((seq, messages::head(db, seq)?))
}

/// Where the agent can go back to so as to know all that comes before the message at `seq` and nothing after it.
fn checkpoint(tx: &Tx, thread: &Thread, seq: i64) -> Result<Option<(String, String)>> {
    let last = "SELECT turn FROM messages WHERE thread = ?1 AND seq < ?2 ORDER BY seq DESC LIMIT 1";
    let Some(turn) = tx.one(last, (thread.id, seq))? else { return Ok(None) };
    // A checkpoint is the end of a turn. One that goes on after `seq` has none that fits.
    let goes_on = tx.one::<i64>("SELECT 1 FROM messages WHERE turn = ?1 AND seq >= ?2", (turn, seq))?.is_some();
    let Turn { execution, checkpoint, .. } = tx.get::<Turn>(turn)?;
    let same = execution.provider_id == thread.provider_id && execution.account_id == thread.account_id;
    let goes_back = tx.app.providers.get(&thread.provider_id)?.protocol.is_some_and(Protocol::goes_back);
    let checkpoint = checkpoint.filter(|_| same && goes_back && !goes_on);
    Ok(checkpoint.map(|Checkpoint { session_id, entry }| (session_id, entry)))
}
