//! What agents leave running once they have answered: commands, other agents, watches.
//!
//! What runs is part of the [run](crate::turns) of its agent, and goes with it. What ended is a document.

use crate::{
    error::Result,
    goals, messages,
    store::{Db, Document, Tx},
    team, turns,
};
use agents::Background;
use api::{
    MessageId, ThreadId, TurnId,
    messages::{Head, MessageState, Part, Role, Text},
    threads::{
        BackgroundChanged, BackgroundEnd, BackgroundRecord, BackgroundState, BackgroundTask, BackgroundWork, Thread,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// How many of those that ended are remembered.
const KEPT: usize = 100;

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

/// Its agent went away under it. The conversation says so, and so does its next prompt.
pub fn lose(tx: &mut Tx, thread: ThreadId, known: &mut Vec<BackgroundRecord>, why: BackgroundEnd) -> Result<()> {
    if known.is_empty() {
        return Ok(());
    }
    let names = known.iter().map(|record| format!("\"{}\"", record.task.description)).collect::<Vec<_>>().join(", ");
    let text = format!("Background work did not finish before the agent process exited: {names}.");
    leave(tx, thread, &text)?;
    show(tx, thread, text, "backgroundLost", json!(true))?;
    finish(tx, thread, std::mem::take(known), BackgroundState::Ended, Some(why))?;
    tell(tx, thread, known)
}

/// Says something under the last turn of a conversation. `name` tells the clients what it is.
fn show(tx: &mut Tx, thread: ThreadId, text: String, name: &str, value: Value) -> Result<()> {
    let last = "SELECT turn FROM messages WHERE thread = ?1 ORDER BY seq DESC LIMIT 1";
    let Some(turn) = tx.one::<TurnId>(last, [thread])? else { return Ok(()) };
    let (id, role, state) = (MessageId::new(), Role::System, MessageState::Complete);
    let head = Head { id, thread_id: thread, turn_id: turn, role, state, created_at: tx.now };
    let more = [(name.to_string(), value)].into_iter().collect();
    messages::add(tx, head, &[Part::Text(Text { text, more, ..Text::default() })]).map(drop)
}

/// Its agent is about to be closed, because its program is replaced. The conversation says so, and so does what its agent
/// is told next.
pub fn cut(tx: &mut Tx, thread: ThreadId, known: &mut Vec<BackgroundRecord>) -> Result<()> {
    let Some(provider) = known.first().map(|record| record.provider_id.clone()) else { return Ok(()) };
    let name = tx.app.providers.get(&provider).map_or(provider, |provider| provider.name.clone());
    let mut names: Vec<&str> = vec![];
    for name in known.iter().map(|record| record.task.description.trim()) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    let text = format!(
        "An update of {name} ended your background work ({}). Check its result and start again what did not finish, then \
         go on with your task.",
        names.join(", ")
    );
    leave(tx, thread, &text)?;
    // A turn that stands still says it itself, when it goes on.
    if !turns::has_running(tx, thread)? {
        let label = format!("Background work ended by the {name} update");
        show(tx, thread, text, "displayText", json!(label))?;
    }
    finish(tx, thread, std::mem::take(known), BackgroundState::Ended, Some(BackgroundEnd::SessionEnded))?;
    tell(tx, thread, known)
}

/// The next prompt of a conversation begins with this.
pub fn leave(tx: &mut Tx, thread: ThreadId, text: &str) -> Result<()> {
    let before = take_loss(tx, thread)?.map(|before| before + "\n\n").unwrap_or_default();
    Lost(Some(before + text)).put(tx, thread)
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
