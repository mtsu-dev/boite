//! What agents leave running once they have answered: commands, other agents, watches.
//!
//! What runs is part of the [run](crate::turns) of its agent, and goes with it. What ended is a document.

use crate::{
    error::Result,
    goals, messages,
    store::{Db, Document, Tx},
    team, words,
};
use agents::{Background, Command};
use api::{
    MessageId, ThreadId, TurnId,
    messages::{Head, MessageState, Part, Role, Text},
    threads::{
        BackgroundChanged, BackgroundEnd, BackgroundRecord, BackgroundState, BackgroundTask, BackgroundWork, Thread,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// How many of those that ended are remembered.
const KEPT: usize = 100;
/// How much is told of one that was lost.
const LONGEST: usize = 1200;

#[derive(Default, Serialize, Deserialize)]
struct Ended(Vec<BackgroundRecord>);

impl Document for Ended {
    const NAME: &'static str = "background";
    type Id = ThreadId;
}

/// What the next prompt has to say of what ended with its agent.
#[derive(Default, Serialize, Deserialize)]
struct Lost(Option<String>);

impl Document for Lost {
    const NAME: &'static str = "lost";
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
        known.push(BackgroundRecord {
            task: BackgroundTask { id, kind, description, tool_id, started_at },
            thread_id,
            provider_id: thread.provider_id.clone(),
            session_generation: thread.session_generation,
            parent_turn_id: same.map_or(parent_turn_id, |same| same.parent_turn_id),
            state: BackgroundState::Running,
            observed_at: now,
            finished_at: None,
            reason: None,
        });
    }
    finish(tx, thread_id, before, BackgroundState::Ended, Some(BackgroundEnd::NoLongerReported))?;
    tell(tx, thread_id, known)
}

/// Its agent is about to be closed, because a person stopped all of it.
pub fn cancel(tx: &mut Tx, thread: ThreadId, known: &mut Vec<BackgroundRecord>) -> Result<()> {
    finish(tx, thread, std::mem::take(known), BackgroundState::Cancelled, None)?;
    tell(tx, thread, known)
}

/// Its agent went away under it, with what it would have started later. The conversation says so, and so does its next
/// prompt.
pub fn lose(
    tx: &mut Tx,
    thread: ThreadId,
    known: &mut Vec<BackgroundRecord>,
    jobs: &[String],
    why: BackgroundEnd,
) -> Result<()> {
    if known.is_empty() && jobs.is_empty() {
        return Ok(());
    }
    let jobs = jobs.iter().map(|job| format!("scheduled job: {job}"));
    let names = known.iter().map(|record| record.task.description.clone()).chain(jobs);
    let names =
        names.map(|name| format!("\"{}\"", words::cut(&words::line(&name), LONGEST))).collect::<Vec<_>>().join(", ");
    let text = format!("Background work did not finish before the agent process exited: {names}.");
    tell_next(tx, thread, &text)?;
    if let Some(turn) =
        tx.one::<TurnId>("SELECT turn FROM messages WHERE thread = ?1 ORDER BY seq DESC LIMIT 1", [thread])?
    {
        let (id, role, state) = (MessageId::new(), Role::System, MessageState::Complete);
        let head = Head { id, thread_id: thread, turn_id: turn, role, state, created_at: tx.now };
        let more = [("backgroundLost".to_string(), json!(true))].into_iter().collect();
        messages::add(tx, head, &[Part::Text(Text { text, more, ..Text::default() })])?;
    }
    finish(tx, thread, std::mem::take(known), BackgroundState::Ended, Some(why))?;
    tell(tx, thread, known)
}

/// The next prompt of a conversation begins with this.
pub fn leave(tx: &mut Tx, thread: ThreadId, text: &str) -> Result<()> {
    let before = take_loss(tx, thread)?.map(|before| before + "\n\n").unwrap_or_default();
    Lost(Some(before + text)).put(tx, thread)
}

/// The prompt that waits for another process of the agent hears of it, or else the one after.
fn tell_next(tx: &mut Tx, thread: ThreadId, lost: &str) -> Result<()> {
    let sql = "SELECT seq, data FROM commands WHERE thread = ?1 AND data LIKE '{\"Prompt\"%' ORDER BY seq LIMIT 1";
    let waiting = tx.all(sql, [thread], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))?;
    for (seq, data) in waiting {
        let mut command = serde_json::from_str(&data)?;
        if let Command::Prompt(prompt) = &mut command
            && !words::is_command(&prompt.text)
        {
            prompt.text = format!("{lost}\n\n{}", prompt.text);
            let told = (serde_json::to_string(&command)?, seq);
            return tx.execute("UPDATE commands SET data = ?1 WHERE seq = ?2", told).map(drop);
        }
    }
    leave(tx, thread, lost)
}

/// What the next prompt has to say of it, once.
pub fn take_loss(tx: &mut Tx, thread: ThreadId) -> Result<Option<String>> {
    let lost = Lost::of(tx, thread)?.0;
    Lost::forget(tx, thread)?;
    Ok(lost)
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
    team::work_ended(tx, thread, &gone, reason)?;
    let mut all = ended(tx, thread)?;
    all.extend(gone.into_iter().map(|record| BackgroundRecord {
        state,
        reason,
        observed_at: now,
        finished_at: Some(now),
        ..record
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
        tx.edit(thread_id, |thread: &mut Thread| thread.background_work = work)?;
    }
    let tasks = running.iter().map(|record| record.task.clone()).collect();
    let history = [ended(tx, thread_id)?, running.to_vec()].concat();
    tx.emit(&BackgroundChanged { thread_id, tasks, history });
    Ok(())
}
