//! What a person changes of a conversation while its turn runs.
//!
//! An effort and a speed reach the turn when its agent takes them on the way, or else the next one. The permissions never
//! wait: an agent that cannot change them stops, and goes on with the same turn under the new ones.

use super::{active, begin::opening, run::Run, session, switched, tell};
use crate::{asks, error::Result, store::Tx};
use agents::{Codec, Command, Out, Session};
use api::{
    TurnId,
    threads::{PermissionMode, Thread},
    turns::{StartedOn, Turn, TurnStatus},
};

/// The document that names the turns whose agent stops to come back with other permissions.
const MOVING: &str = "moving";

/// A person chose something else than what a conversation was on `before`.
pub fn chosen(tx: &mut Tx, before: &Thread, thread: &Thread) -> Result<()> {
    let is_same = (before.account_id, &before.model) == (thread.account_id, &thread.model);
    let mode_only = is_same && (&before.effort, &before.speed) == (&thread.effort, &thread.speed);
    for turn in active(tx, thread.id)? {
        let is_known = turn.execution.selection_version == before.selection_version;
        if turn.status != TurnStatus::Running {
            if mode_only && is_known {
                take(tx, turn.id, thread)?;
            }
            continue;
        }
        let at_work = "SELECT 1 FROM runs WHERE id = ?1 AND data ->> 'turn' = ?2";
        if tx.one::<i64>(at_work, (thread.id, turn.id))?.is_some() {
            session::review(tx, thread.id);
        } else if is_same && is_known {
            // Its agent is not told yet, so it starts on this.
            take(tx, turn.id, thread)?;
            switched::say_again(tx, turn.id, Some(thread.effort.clone()))?;
        }
    }
    Ok(())
}

fn take(tx: &mut Tx, turn: TurnId, thread: &Thread) -> Result<()> {
    let change = |turn: &mut Turn| {
        let on = &mut turn.execution;
        (on.effort, on.speed) = (thread.effort.clone(), thread.speed.clone());
        (on.permission_mode, on.selection_version) = (thread.permission_mode, thread.selection_version);
    };
    tx.edit(turn, change).map(drop)
}

/// Has the agent of a turn go on with what its conversation is on now. Says whether it has to stop for that.
pub fn follow(tx: &mut Tx, run: &mut Run, codec: &mut dyn Codec, turn: TurnId, out: &mut Out) -> Result<bool> {
    let (thread, turn) = (tx.get::<Thread>(run.thread)?, tx.get::<Turn>(turn)?);
    let on = &turn.execution;
    // An effort means nothing on another model, and what was chosen before the turn began was not for it.
    let is_same = (on.account_id, &on.model) == (thread.account_id, &thread.model);
    let is_for_it = is_same && run.chosen != thread.selection_version;
    let (effort, speed) = if is_for_it { (&thread.effort, &thread.speed) } else { (&on.effort, &on.speed) };
    let wanted = (effort.clone(), speed.clone(), thread.permission_mode);
    if wanted == (on.effort.clone(), on.speed.clone(), on.permission_mode) {
        return Ok(false);
    }
    let (effort, speed, permission_mode) = wanted;
    let wanted = Session { effort, speed, permission_mode, ..run.session.clone() };
    let now = codec.adapt_now(&run.session, &wanted, out);
    let turn = tx.edit(turn.id, |turn: &mut Turn| {
        let on = &mut turn.execution;
        if (&on.effort, &on.speed) != (&now.effort, &now.speed) {
            let started_on = StartedOn { effort: on.effort.clone(), speed: on.speed.clone() };
            on.started_on.get_or_insert(started_on);
            (on.effort, on.speed) = (now.effort.clone(), now.speed.clone());
        }
        on.permission_mode = now.permission_mode;
        if is_same && now == wanted {
            on.selection_version = thread.selection_version;
        }
    })?;
    if now.permission_mode != run.session.permission_mode && trusts(now.permission_mode) {
        asks::allow_all(tx, thread.id)?;
    }
    run.session = now;
    let stops = run.session.permission_mode != wanted.permission_mode;
    if stops {
        let mut moving = tx.document::<Vec<TurnId>>(MOVING)?;
        moving.push(turn.id);
        tx.put_document(MOVING, &moving)?;
    }
    Ok(stops)
}

fn trusts(mode: PermissionMode) -> bool {
    matches!(mode, PermissionMode::Yolo | PermissionMode::BypassPermissions)
}

/// Its agent stopped, or a person wants the turn to end. Says whether it was to go on with other permissions.
pub fn forget(tx: &mut Tx, turn: TurnId) -> Result<bool> {
    let mut moving = tx.document::<Vec<TurnId>>(MOVING)?;
    let is_moving = moving.contains(&turn);
    if is_moving {
        moving.retain(|moving| *moving != turn);
        tx.put_document(MOVING, &moving)?;
    }
    Ok(is_moving)
}

/// The agent stopped, and is told to go on.
pub fn go_on(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let thread = tx.get::<Thread>(turn.thread_id)?;
    let turn = tx.edit(turn.id, |turn: &mut Turn| turn.execution.permission_mode = thread.permission_mode)?;
    let mut command = opening(tx, &turn)?;
    if let Command::Prompt(prompt) = &mut command
        && thread.session_id.is_some()
    {
        let mode = serde_json::to_value(thread.permission_mode)?;
        prompt.text = format!(
            "The user set permission mode to {}. Resume where you stopped, keeping later instructions.\n\nRequest for \
             reference:\n{}",
            mode.as_str().unwrap_or_default(),
            prompt.text
        );
    }
    tell(tx, thread.id, &command)
}
