//! Going back in a conversation, and going on from a point of it in another one.
//!
//! The agent has to know what the person sees and nothing else. Where a turn left a [`Checkpoint`] and its agent can go
//! back to one, its own conversation resumes there. Otherwise it starts another, and the next prompt
//! [tells it](messages::prompt) what was said. The files of the turns that go [go back](checkpoints::rewind) with them.

mod pictures;

use super::{
    new::created,
    opened::whole,
    refuse_busy,
    tidy::{self, Coming},
};
use crate::{
    App,
    aside::Seen,
    asks, attachments, background, checkpoints, contacts, drafts,
    error::{Error, Result, log, refuse},
    goals,
    messages::{self, Copying},
    moves,
    providers::models,
    router::Ctx,
    snapshot::Undo,
    store::{Db, Document, Tx},
    turns::{self, Elsewhere},
    worktrees::{self, Made, New},
};
use agents::Protocol;
use api::{
    Json, MessageId, ThreadId, TurnId,
    activity::Activity,
    branches::{
        Checkpoint, Files, ForkOrigin, ForkParams, Memory, PointParams, Restored, RewindParams, Rewound, Truncated,
        Unrewound,
    },
    messages::{Head, MessageState, Role},
    moves::Notice,
    projects::Project,
    threads::{Context, PromptCache, Thread, ThreadStatus},
    turns::Turn,
    worktrees::Start,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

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
    #[serde(default)]
    prompt_cache: Option<PromptCache>,
    /// Of the conversation once cut. It has changed since if this has.
    generation: u64,
    #[serde(default)]
    move_note: Option<Notice>,
    /// Its goal and its loop, before and after.
    activity: [Activity; 2],
    /// What gives the files back.
    files: Option<Undo>,
}

impl Document for Rewind {
    const NAME: &'static str = "rewound";
    type Id = ThreadId;
}

pub async fn rewind(ctx: Ctx, asked: RewindParams) -> Result<Rewound> {
    let (thread, turns, inside, left) = ctx.app.read(|view| {
        let (thread, seq) = editable(view, asked.point)?;
        let sql = "SELECT id FROM turns WHERE thread = ?1 AND data ->> 'startedAt' IS NOT NULL
                      AND EXISTS (SELECT 1 FROM messages WHERE turn = turns.id AND seq >= ?2) ORDER BY queued, rowid";
        let turns = view.all(sql, (thread.id, seq), |row| row.get::<_, TurnId>(0))?;
        // One that began with an earlier message has done more than what goes.
        let earlier = "SELECT 1 FROM messages WHERE seq < ?1 AND turn = (SELECT turn FROM messages WHERE seq = ?1)";
        let (session_id, session_resume_at) = checkpoint(view.app, view, &thread, seq)?.unzip();
        let left = Thread { session_id, session_resume_at, ..thread.clone() };
        Ok((thread, turns, view.one::<i64>(earlier, [seq])?.is_some(), left))
    })?;
    if asked.images {
        pictures::check(ctx.app, &left, &turns).await?;
    }
    let (files, undo) = checkpoints::rewind(ctx.app, &thread, &turns, inside).await?;
    let cut = ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| {
        if asked.images {
            // The files that came back can name another model.
            models::refuse_pictures(tx.app, tx, &left)?;
        }
        cut(tx, asked, files, undo.as_ref())
    });
    if let (Err(_), Some(undo)) = (&cut, &undo) {
        back(ctx, undo).await;
    }
    cut
}

/// Gives the files back as they were before a change that the messages did not follow.
async fn back(ctx: Ctx, undo: &Undo) {
    if let Err(error) = checkpoints::undo(ctx.app, undo).await {
        log!("files of a change that was refused: {error:?}");
    }
}

/// The conversation of a message that can be edited, and the place of that message.
fn editable(db: &Db, point: PointParams) -> Result<(Thread, i64)> {
    let thread = db.get::<Thread>(point.thread_id)?;
    let PointParams { thread_id, message_id } = point;
    if thread.archived {
        refuse!(
            { "says": "archived-write", "threadId": thread_id, "field": "archived", "expected": false },
            "This conversation is archived. Bring it back to write in it."
        );
    }
    moves::refuse_locked(&thread)?;
    refuse_busy(db, &thread)?;
    let Some((seq, head)) = found(db, point)? else {
        let data = json!({ "threadId": thread_id, "field": "messageId", "messageId": message_id, "expected": "a user message of this thread" });
        return Err(Error::Because(format!("message {message_id} is not one of this conversation"), data));
    };
    if head.role != Role::User {
        refuse!(
            {
                "says": "edit-other", "threadId": thread_id, "field": "messageId", "messageId": message_id,
                "role": head.role, "expected": "user"
            },
            "Only a message you sent can be edited."
        );
    }
    Ok((thread, seq))
}

fn cut(tx: &mut Tx, asked: RewindParams, files: Option<Files>, undo: Option<&Undo>) -> Result<Rewound> {
    let RewindParams { point, keep, .. } = asked;
    let PointParams { thread_id, message_id } = point;
    let (thread, seq) = editable(tx, point)?;
    let ((prompt, preview_references), attachments) = messages::as_written(tx, seq)?;
    let attachments = attachments::give_back(tx.app, tx, attachments)?;
    let checkpoint = checkpoint(tx.app, tx, &thread, seq)?;
    let session = if checkpoint.is_some() { Memory::Native } else { Memory::Seeded };

    // What the agent left running may wait to be allowed something, in a conversation at rest.
    asks::withdraw(tx, thread_id, None)?;
    forget(tx, thread_id)?;
    let under = ThreadId::new();
    moves::unsay(tx, &thread, seq)?;
    asks::close_all(tx, thread_id)?;
    messages::move_from(tx, thread_id, seq, under)?;
    background::cut(tx, thread_id, seq)?;
    let activity = goals::cut(tx, thread_id, under)?;
    let generation = go_on(tx, thread_id, checkpoint.unzip(), (None, None))?;
    let Thread { session_id, session_resume_at, context, prompt_cache, move_note, .. } = thread;
    let files_back = undo.cloned();
    let out = Held {
        under,
        first: message_id,
        session_id,
        session_resume_at,
        context,
        prompt_cache,
        generation,
        move_note,
        activity,
        files: files_back,
    };
    Rewind(Some(out)).put(tx, thread_id)?;
    if !keep {
        forget(tx, thread_id)?;
    }
    tx.emit(&Truncated(point));
    Ok(Rewound { thread: whole(tx, thread_id)?, prompt, attachments, preview_references, session, files })
}

pub async fn unrewind(ctx: Ctx, point: PointParams) -> Result<Unrewound> {
    let undo = ctx.app.read(|view| taken_out(view, point))?.files;
    let redo = match &undo {
        // The files first: when one changed since, all of it stays as it is.
        Some(undo) => Some(checkpoints::undo(ctx.app, undo).await?),
        None => None,
    };
    let files = redo.as_ref().map(checkpoints::restored).unwrap_or_default();
    let put_back = ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| put_back(tx, point, files));
    if let (Err(_), Some(redo)) = (&put_back, &redo) {
        back(ctx, redo).await;
    }
    put_back
}

/// What the last rewind of a conversation took out, if it was from this message on and nothing happened since.
fn taken_out(db: &Db, PointParams { thread_id, message_id }: PointParams) -> Result<Held> {
    let thread = db.get::<Thread>(thread_id)?;
    moves::refuse_locked(&thread)?;
    refuse_busy(db, &thread)?;
    let kept = Rewind::of(db, thread_id)?.0;
    let kept = kept.filter(|kept| kept.first == message_id && kept.generation == thread.session_generation);
    let Some(kept) = kept else {
        refuse!(
            { "says": "undo-none", "threadId": thread_id, "field": "messageId", "messageId": message_id,
              "expected": "the message the last /undo of this conversation removed" },
            "nothing to put back: the conversation changed since this undo"
        );
    };
    Ok(kept)
}

fn put_back(tx: &mut Tx, point: PointParams, files: Files) -> Result<Unrewound> {
    let (thread_id, kept) = (point.thread_id, taken_out(tx, point)?);
    messages::move_from(tx, kept.under, 0, thread_id)?;
    // It was not there if the conversation was gone through meanwhile.
    messages::came_late(tx, thread_id)?;
    goals::give_back(tx, thread_id, kept.activity)?;
    tx.edit(thread_id, |thread: &mut Thread| thread.move_note = kept.move_note)?;
    go_on(tx, thread_id, (kept.session_id, kept.session_resume_at), (kept.context, kept.prompt_cache))?;
    Rewind::forget(tx, thread_id)?;
    tx.emit(&Restored(point));
    Ok(Unrewound { thread: whole(tx, thread_id)?, files })
}

/// Has the next prompt go on from `session`, or from what it is told when there is none. An agent that knows more leaves.
fn go_on(
    tx: &mut Tx,
    id: ThreadId,
    session: (Option<String>, Option<String>),
    known: (Option<Context>, Option<PromptCache>),
) -> Result<u64> {
    drafts::pause(tx, id)?;
    let now = tx.now;
    let thread = tx.edit(id, |thread: &mut Thread| {
        (thread.session_id, thread.session_resume_at) = session;
        thread.session_generation += 1;
        (thread.context, thread.prompt_cache) = known;
        thread.status = ThreadStatus::Idle;
        (thread.retry, thread.recovery, thread.wake) = (None, None, None);
        thread.updated_at = now;
    })?;
    turns::review(tx, id);
    Ok(thread.session_generation)
}

/// What the last rewind took out will not come back: something else is said, or the conversation goes.
pub fn forget(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let Some(Held { under, .. }) = Rewind::of(tx, thread)?.0 else { return Ok(()) };
    Rewind::forget(tx, thread)?;
    tx.execute("DELETE FROM checkpoints WHERE id IN (SELECT id FROM turns WHERE thread = ?1)", [under])?;
    let is_private = tx.find::<Thread>(thread)?.is_some_and(|thread| thread.incognito);
    tidy::forget_words(tx, under, thread, is_private)
}

pub async fn fork(ctx: Ctx, ForkParams { point, worktree }: ForkParams) -> Result<Json<Thread>> {
    let (source, project) = ctx.app.read(|view| {
        copied(view, point)?;
        let source = view.get::<Thread>(point.thread_id)?;
        let project = source.project_id.map(|project| view.get::<Project>(project)).transpose()?;
        Ok((source, project))
    })?;
    if !worktree {
        let said = say_again(ctx.app, point).await?;
        return ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| copy(tx, point, said, None));
    }
    let Some(project) = project else {
        refuse!({ "says": "fork-project" }, "Only a conversation of a project can be forked into a worktree.")
    };
    // From where the source is, or the agent would not find what it speaks of.
    let Some(commit) = worktrees::head(ctx.app, &project, &source.cwd).await? else {
        refuse!({ "says": "fork-commit", "folder": source.cwd }, "{} has no commit to start from.", source.cwd);
    };
    let start = Some(Start { commit, fallback: None, diverged: None });
    let new = New { start, ..New::default() };
    let said = say_again(ctx.app, point).await?;
    worktrees::add(ctx, &project, new, |tx, made| copy(tx, point, said, Some(made))).await
}

/// Has all that was said up to a message said again where no conversation is yet, a piece at a time: it can be hundreds
/// of megabytes, and everybody waits for each change.
async fn say_again(app: &'static App, point: PointParams) -> Result<(Copying, Coming)> {
    host::task::spawn_blocking(move || {
        let (mut said, coming) = app.write(|tx| {
            may_copy(&tx.get(point.thread_id)?)?;
            let said = Copying::new(point.thread_id, find(tx, point)?.0);
            let coming = Coming::new(tx, said.to)?;
            Ok((said, coming))
        })?;
        while app.write(|tx| said.say_some(tx))? {}
        Ok((said, coming))
    })
    .await?
}

fn may_copy(source: &Thread) -> Result<()> {
    moves::refuse_locked(source)?;
    if source.incognito {
        refuse!(
            {
                "says": "fork-incognito", "threadId": source.id, "field": "threadId",
                "expected": "a conversation that is not incognito"
            },
            "An incognito conversation cannot be forked: the copy would outlive it."
        );
    }
    if source.agent_session_id.is_some() {
        refuse!(
            {
                "says": "fork-mochi", "threadId": source.id, "field": "threadId",
                "expected": "a conversation of a project"
            },
            "The conversation of a mochi has no project to fork into."
        );
    }
    Ok(())
}

/// The message a fork ends with, once it is whole.
fn copied(db: &Db, point: PointParams) -> Result<(i64, Head)> {
    let (seq, head) = find(db, point)?;
    if head.state == MessageState::Streaming {
        refuse!(
            {
                "says": "fork-writing", "threadId": point.thread_id, "field": "messageId",
                "messageId": point.message_id, "expected": "a finished message"
            },
            "This message is still being written. Fork once it is complete."
        );
    }
    Ok((seq, head))
}

/// The last change of a fork. Something may have become of the conversation since the first.
fn copy(tx: &mut Tx, point: PointParams, said: (Copying, Coming), own: Option<&Made>) -> Result<Json<Thread>> {
    let (seq, head) = copied(tx, point)?;
    let source: Thread = tx.get(point.thread_id)?;
    may_copy(&source)?;
    // Most agents find their conversation by the folder it was in.
    let is_near = own.is_none() || protocol(tx.app, &source)?.is_some_and(Protocol::goes_anywhere);
    let checkpoint = if is_near { checkpoint(tx.app, tx, &source, seq + 1)? } else { None };
    let thread = copy_to(tx, source, head, said, checkpoint, own)?;
    created(tx, &thread)
}

/// A conversation as it was when a question was asked beside it, which ends with that question and its answer. `take`
/// gives these two, in the change that makes the conversation.
pub async fn fork_aside(
    ctx: Ctx,
    thread_id: ThreadId,
    seen: Seen,
    take: impl FnOnce(&mut Tx) -> Result<(String, String)>,
) -> Result<Json<Thread>> {
    let point = PointParams { thread_id, message_id: seen.last };
    ctx.app.read(|view| refuse_archived(&view.get(thread_id)?))?;
    let said = say_again(ctx.app, point).await?;
    ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| {
        let asked = take(tx)?;
        copy_aside(tx, point, seen.parts, asked, said)
    })
}

fn refuse_archived(source: &Thread) -> Result<()> {
    if source.archived {
        refuse!(
            { "says": "archived-fork", "field": "archived", "expected": false },
            "This conversation is archived. Bring it back to go on from it."
        );
    }
    Ok(())
}

fn copy_aside(
    tx: &mut Tx,
    point: PointParams,
    parts: u32,
    (question, answer): (String, String),
    said: (Copying, Coming),
) -> Result<Json<Thread>> {
    let source = tx.get::<Thread>(point.thread_id)?;
    refuse_archived(&source)?;
    may_copy(&source)?;
    let (_, head) = find(tx, point)?;
    // Its agent never heard the question: it is told everything.
    let thread = copy_to(tx, source, head, said, None, None)?;
    let later = "DELETE FROM parts WHERE message = (SELECT max(seq) FROM messages WHERE thread = ?1) AND idx >= ?2";
    tx.execute(later, (thread.id, parts))?;
    let (asked, answered) = ((tx.now, vec![question.into()]), (tx.now, vec![answer.into()]));
    turns::add_done(tx, &thread, &Elsewhere { asked, answered, ended: tx.now })?;
    created(tx, &thread)
}

fn copy_to(
    tx: &mut Tx,
    source: Thread,
    head: Head,
    (said, coming): (Copying, Coming),
    checkpoint: Option<(String, String)>,
    own: Option<&Made>,
) -> Result<Thread> {
    let from = source.id;
    let mode = if checkpoint.is_some() { Memory::Native } else { Memory::Seeded };
    let (session_id, session_resume_at) = checkpoint.unzip();
    let thread = Thread {
        cwd: own.map_or(source.cwd, |made| made.path.clone()),
        branch: own.map_or(source.branch, |made| Some(made.branch.clone())),
        worktree_start: own.map_or(source.worktree_start, |made| Some(made.start.clone())),
        branch_naming_pending: own.is_some(),
        worktree_removed: None,
        folder_gone: None,
        id: said.to,
        parent_thread_id: None,
        parent_is_bot: false,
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
        request_since: None,
        waited: None,
        waiting_since: None,
        context: None,
        prompt_cache: None,
        open_questions: 0,
        unread: false,
        first_unread_message_id: None,
        archived: false,
        archived_at: None,
        archive_reason: None,
        created_by: None,
        done_at: None,
        pinned: false,
        snoozed_until: None,
        wake: None,
        retry: None,
        recovery: None,
        background_work: None,
        pull_request_watches: vec![],
        activity_controls: None,
        background_wait: None,
        interruption_read_at: None,
        subagent_questions: vec![],
        remote_subagents: None,
        machine_move: None,
        pending_move: None,
        move_note: None,
        created_at: tx.now,
        updated_at: tx.now,
        ..source
    };
    tx.put(&thread)?;
    said.end(tx)?;
    coming.arrive(tx)?;
    contacts::copied(tx, from, thread.id)?;
    Ok(thread)
}

/// The place of a message in the journal, and what it is.
fn find(db: &Db, point: PointParams) -> Result<(i64, Head)> {
    found(db, point)?.ok_or_else(|| Error::missing("message", point.message_id))
}

fn found(db: &Db, PointParams { thread_id, message_id }: PointParams) -> Result<Option<(i64, Head)>> {
    let seq = db.one::<i64>("SELECT seq FROM messages WHERE id = ?1 AND thread = ?2", (message_id, thread_id))?;
    seq.map(|seq| Ok((seq, messages::head(db, seq)?))).transpose()
}

fn protocol(app: &App, thread: &Thread) -> Result<Option<Protocol>> {
    Ok(app.providers.get(&thread.provider_id)?.protocol)
}

/// Where the agent can go back to so as to know all that comes before the message at `seq` and nothing after it.
fn checkpoint(app: &App, db: &Db, thread: &Thread, seq: i64) -> Result<Option<(String, String)>> {
    let last = "SELECT turn FROM messages WHERE thread = ?1 AND seq < ?2 ORDER BY seq DESC LIMIT 1";
    let Some(turn) = db.one(last, (thread.id, seq))? else { return Ok(None) };
    // A checkpoint is the end of a turn. One that goes on after `seq` has none that fits.
    let goes_on = db.one::<i64>("SELECT 1 FROM messages WHERE turn = ?1 AND seq >= ?2", (turn, seq))?.is_some();
    let Turn { execution, checkpoint, .. } = db.get::<Turn>(turn)?;
    // Its session is found from the folder it was in.
    let moved = moves::since(db, thread, seq)?.is_some();
    let same = !moved && execution.provider_id == thread.provider_id && execution.account_id == thread.account_id;
    let goes_back = protocol(app, thread)?.is_some_and(Protocol::goes_back);
    let checkpoint = checkpoint.filter(|_| same && goes_back && !goes_on && !thread.is_private());
    Ok(checkpoint.map(|Checkpoint { session_id, entry }| (session_id, entry)))
}
