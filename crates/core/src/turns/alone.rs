//! Turns that no person asked for: the agent goes on because something it left running ended, or because it had asked
//! to be [woken](wake).

use super::{active, new_turn, pump, run::Run, say, started};
use crate::{
    error::Result,
    store::Tx,
    timers::{self, Timer},
};
use api::{
    ThreadId, Time, TurnId,
    messages::{Part, Role, Text},
    threads::{Thread, Wake},
    turns::{Operation, Turn, TurnStatus},
};
use serde_json::{Value, json};
use std::time::Duration;

/// The call an agent makes to be woken.
pub const WAKE: &str = "ScheduleWakeup";
/// How long an agent that still runs has to wake by itself.
const GRACE: Duration = Duration::from_secs(30);

/// Writes a turn whose first words are not a person's.
pub fn add(tx: &mut Tx, thread: ThreadId, operation: Operation, text: String, label: &str) -> Result<Turn> {
    let turn = new_turn(&tx.get(thread)?, tx.now, Some(operation));
    let more = [("displayText".to_string(), json!(label))].into_iter().collect();
    say(tx, &turn, Role::System, &[Part::Text(Text { text, more, ..Text::default() })])?;
    tx.put(&turn)?;
    Ok(turn)
}

/// Has an agent go on when nothing else runs.
pub fn go_on(tx: &mut Tx, thread: ThreadId, operation: Operation, text: String, label: &str) -> Result<()> {
    add(tx, thread, operation, text, label)?;
    pump(tx, thread)
}

/// The agent has started a turn by itself. One that it was about to be given waits behind it.
pub fn begun(tx: &mut Tx, thread: ThreadId, text: String, label: Option<String>) -> Result<TurnId> {
    for turn in active(tx, thread)?.iter().filter(|turn| turn.status == TurnStatus::Running) {
        tx.edit(turn.id, |turn: &mut Turn| (turn.status, turn.started_at) = (TurnStatus::Queued, None))?;
        tx.execute("DELETE FROM commands WHERE thread = ?1 AND data NOT LIKE '{\"Steer\"%'", [thread])?;
    }
    let turn = add(tx, thread, Operation::Background, text, label.as_deref().unwrap_or("Background work finished"))?;
    tx.edit(thread, |thread: &mut Thread| thread.wake = None)?;
    Ok(started(tx, turn.id)?.id)
}

/// The agent asks to be woken, or no longer wants to be.
pub fn ask(tx: &mut Tx, thread: ThreadId, turn_id: TurnId, input: &Value) -> Result<()> {
    let text = |name: &str| input[name].as_str().map(str::to_string);
    let wake = if input["stop"] == true {
        None
    } else {
        let delay = Duration::from_secs(input["delaySeconds"].as_f64().unwrap_or(0.0).clamp(60.0, 3600.0) as u64);
        let at = tx.now + delay;
        timers::set(tx, &Timer::Wake(thread), at)?;
        Some(Wake { at, prompt: text("prompt").unwrap_or_default(), reason: text("reason"), turn_id })
    };
    tx.edit(thread, |thread: &mut Thread| thread.wake = wake).map(drop)
}

pub fn wake(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let Some(Wake { at, prompt, .. }) = tx.find::<Thread>(thread)?.and_then(|thread| thread.wake) else {
        return Ok(());
    };
    let grace: Time = at + GRACE;
    if tx.find::<Run>(thread)?.is_some() && tx.now < grace {
        return timers::set(tx, &Timer::Wake(thread), grace);
    }
    // Its own word for "go on as you were".
    let text = if prompt.is_empty() || prompt.starts_with("<<autonomous-loop") {
        "Your scheduled wake is due: continue the task you were pacing yourself on, and call ScheduleWakeup again if \
         more is left."
            .into()
    } else {
        prompt
    };
    tx.edit(thread, |thread: &mut Thread| thread.wake = None)?;
    go_on(tx, thread, Operation::Background, text, "Scheduled wake")
}
