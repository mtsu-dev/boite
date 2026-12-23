//! What agents leave running once they have answered: commands, other agents, watches.
//!
//! What runs is part of the [run](crate::turns) of its agent, and goes with it. What ended is a document.

use crate::{
    error::Result,
    goals, messages,
    store::{Db, Document, Tx},
    team,
    timers::{self, Timer},
    turns,
};
use agents::Background;
use api::{
    MessageId, ThreadId, TurnId,
    messages::{Head, MessageState, Part, Role, Text},
    threads::{
        BackgroundChanged, BackgroundEnd, BackgroundRecord, BackgroundState, BackgroundTask, BackgroundWork,
        Interruption, Thread,
    },
    turns::Turn,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::Duration;

/// How many of those that ended are remembered.
const KEPT: usize = 100;
/// How long an agent has to go on by itself once what it left running is over.
const GRACE: Duration = Duration::from_secs(30);

#[derive(Default, Serialize, Deserialize)]
struct Ended(Vec<BackgroundRecord>);

impl Document for Ended {
    const NAME: &'static str = "background";
    type Id = ThreadId;
}

/// What the next prompt has to say of what ended with its agent. It is said again if the turn that said it fails.
#[derive(Default, Serialize, Deserialize)]
struct Lost {
    waits: Option<String>,
    said: Option<(TurnId, String)>,
}

impl Document for Lost {
    const NAME: &'static str = "losses";
    type Id = ThreadId;
}

pub fn running(db: &Db, thread: ThreadId) -> Result<Vec<BackgroundRecord>> {
    let known = db.one::<Option<String>>("SELECT data -> 'background' FROM runs WHERE id = ?1", [thread])?.flatten();
    Ok(known.map(|known| serde_json::from_str(&known)).transpose()?.unwrap_or_default())
}

pub fn ended(db: &Db, thread: ThreadId) -> Result<Vec<BackgroundRecord>> {
    Ok(Ended::of(db, thread)?.0)
}

/// The agent tells what it has running now. What it no longer tells of has ended, one way or another.
pub fn follow(
    tx: &mut Tx,
    thread_id: ThreadId,
    parent_turn_id: Option<TurnId>,
    known: &mut Vec<BackgroundRecord>,
    told: Vec<Background>,
) -> Result<()> {
    let now = tx.now;
    let thread = tx.get::<Thread>(thread_id)?;
    let mut before = std::mem::take(known);
    for Background { id, kind, description, tool_id } in told {
        let same = before.iter().position(|record| record.task.id == id).map(|index| before.remove(index));
        let started_at = same.as_ref().map_or(now, |same| same.task.started_at);
        let task = BackgroundTask { id, kind, description, tool_id, started_at };
        known.push(match same {
            Some(same) => BackgroundRecord { task, observed_at: now, ..same },
            None => BackgroundRecord {
                task,
                thread_id,
                provider_id: thread.provider_id.clone(),
                session_generation: thread.session_generation,
                parent_turn_id,
                checkpoint_turn_id: None,
                state: BackgroundState::Running,
                observed_at: now,
                finished_at: None,
                reason: None,
            },
        });
    }
    finish(tx, thread_id, before, BackgroundState::Ended, Some(BackgroundEnd::NoLongerReported))?;
    tell(tx, thread_id, known)
}

/// The agent tells how one of them ended. It may be gone from its list, or not yet.
pub fn over(
    tx: &mut Tx,
    thread: ThreadId,
    known: &mut [BackgroundRecord],
    id: &str,
    how: BackgroundState,
) -> Result<()> {
    let settle =
        |record: &mut BackgroundRecord| (record.state, record.reason) = (how, Some(BackgroundEnd::ProviderReported));
    if let Some(record) = known.iter_mut().find(|record| record.task.id == id) {
        settle(record);
        return Ok(());
    }
    let mut all = ended(tx, thread)?;
    let unsure =
        |record: &&mut BackgroundRecord| record.task.id == id && record.reason == Some(BackgroundEnd::NoLongerReported);
    let Some(record) = all.iter_mut().rev().find(unsure) else { return Ok(()) };
    settle(record);
    Ended(all).put(tx, thread)?;
    tell(tx, thread, known)
}

/// What a turn had left running that ended since without being done, and what became of it.
pub fn left_by(db: &Db, turn: &Turn) -> Result<Option<(String, Interruption)>> {
    let mut left = ended(db, turn.thread_id)?;
    left.retain(|record| record.checkpoint_turn_id == Some(turn.id) && record.state != BackgroundState::Completed);
    let why = |record: &BackgroundRecord| match (record.reason, record.state) {
        (Some(BackgroundEnd::SessionEnded), _) => Interruption::SessionEnded,
        (Some(BackgroundEnd::CoreRestarted), _) => Interruption::CoreRestarted,
        (Some(BackgroundEnd::NoLongerReported), _) => Interruption::NoLongerReported,
        (_, BackgroundState::Cancelled) => Interruption::Cancelled,
        _ => Interruption::Error,
    };
    let is_gone = |why: &Interruption| matches!(why, Interruption::SessionEnded | Interruption::CoreRestarted);
    let Some(why) = left.iter().map(why).find(is_gone).or_else(|| left.first().map(why)) else { return Ok(None) };
    Ok(Some((names(&left), why)))
}

/// What some of them are about.
pub fn names(records: &[BackgroundRecord]) -> String {
    let mut names: Vec<&str> = vec![];
    for name in records.iter().map(|record| record.task.description.trim()) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names.join(", ")
}

/// Its agent is about to be closed, because a person stopped all of it.
pub fn cancel(tx: &mut Tx, thread: ThreadId, known: &mut Vec<BackgroundRecord>) -> Result<()> {
    finish(tx, thread, std::mem::take(known), BackgroundState::Cancelled, None)?;
    tell(tx, thread, known)
}

/// Its agent went away under it. The conversation says so, and so does its next prompt.
pub fn lose(tx: &mut Tx, thread: ThreadId, known: &mut Vec<BackgroundRecord>, why: BackgroundEnd) -> Result<()> {
    if known.is_empty() {
        return Ok(());
    }
    let names = known.iter().map(|record| format!("\"{}\"", record.task.description)).collect::<Vec<_>>().join(", ");
    let text = format!("Background work did not finish before the agent process exited: {names}.");
    leave(tx, thread, &format!("[Boite: {text} Check the work before rerunning it.]"))?;
    if let Some(turn) =
        tx.one::<TurnId>("SELECT turn FROM messages WHERE thread = ?1 ORDER BY seq DESC LIMIT 1", [thread])?
    {
        let (id, role, state) = (MessageId::new(), Role::System, MessageState::Complete);
        let head = Head { id, thread_id: thread, turn_id: turn, role, state, created_at: tx.now };
        let more = [("backgroundLost".to_string(), json!(true))].into_iter().collect();
        messages::add(tx, head, &[Part::Text(Text { text, more, ..Text::default() })])?;
    }
    let how = if why == BackgroundEnd::CoreRestarted { BackgroundState::Cancelled } else { BackgroundState::Ended };
    finish(tx, thread, std::mem::take(known), how, Some(why))?;
    tell(tx, thread, known)
}

/// The next prompt of a conversation begins with this.
pub fn leave(tx: &mut Tx, thread: ThreadId, text: &str) -> Result<()> {
    let mut lost = Lost::of(tx, thread)?;
    lost.waits = Some(lost.waits.map_or_else(|| text.into(), |before| format!("{before}\n\n{text}")));
    lost.put(tx, thread)
}

/// What the prompt of this turn has to say of it.
pub fn say_loss(tx: &mut Tx, turn: &Turn) -> Result<Option<String>> {
    let Some(text) = Lost::of(tx, turn.thread_id)?.waits else { return Ok(None) };
    Lost { waits: None, said: Some((turn.id, text.clone())) }.put(tx, turn.thread_id)?;
    Ok(Some(text))
}

/// Whether the next prompt has something to say of it.
pub fn owes_loss(db: &Db, thread: ThreadId) -> Result<bool> {
    Ok(Lost::of(db, thread)?.waits.is_some())
}

/// A turn is over. What it had to say of a loss was heard only if it went well.
pub fn turn_over(tx: &mut Tx, turn: &Turn, went_well: bool) -> Result<()> {
    let thread = turn.thread_id;
    let Lost { waits, said: Some((by, text)) } = Lost::of(tx, thread)? else { return Ok(()) };
    if by != turn.id {
        return Ok(());
    }
    let waits =
        if went_well { waits } else { Some(text + &waits.map(|more| format!("\n\n{more}")).unwrap_or_default()) };
    Lost { waits, said: None }.put(tx, thread)
}

/// There is nothing to say of it any more.
pub fn forget_loss(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    Lost::forget(tx, thread)
}

fn finish(
    tx: &mut Tx,
    thread: ThreadId,
    gone: Vec<BackgroundRecord>,
    state: BackgroundState,
    reason: Option<BackgroundEnd>,
) -> Result<()> {
    if gone.is_empty() {
        return Ok(());
    }
    let now = tx.now;
    if reason != Some(BackgroundEnd::NoLongerReported) {
        team::work_ended(tx, thread, &gone, reason)?;
    } else if !turns::has_running(tx, thread)? {
        timers::set(tx, &Timer::Woken(thread), now + GRACE)?;
    }
    let mut all = ended(tx, thread)?;
    all.extend(gone.into_iter().map(|record| {
        // Its agent may have said it before.
        let is_open = record.state == BackgroundState::Running;
        let (state, reason) = if is_open { (state, reason) } else { (record.state, record.reason) };
        BackgroundRecord { state, reason, observed_at: now, finished_at: Some(now), ..record }
    }));
    all.drain(..all.len().saturating_sub(KEPT));
    Ended(all).put(tx, thread)?;
    goals::look(tx, thread)
}

fn tell(tx: &mut Tx, thread_id: ThreadId, running: &[BackgroundRecord]) -> Result<()> {
    let mut kinds = vec![];
    for record in running {
        if !kinds.contains(&record.task.kind) {
            kinds.push(record.task.kind);
        }
    }
    let since = running.iter().map(|record| record.task.started_at).min();
    let work = since.map(|since| BackgroundWork { kinds, since });
    if tx.get::<Thread>(thread_id)?.background_work != work {
        tx.edit(thread_id, |thread: &mut Thread| {
            thread.background_work = work;
            turns::rest(thread);
        })?;
    }
    let tasks = running.iter().map(|record| record.task.clone()).collect();
    let history = [ended(tx, thread_id)?, running.to_vec()].concat();
    tx.emit(&BackgroundChanged { thread_id, tasks, history });
    Ok(())
}
