//! What a person changes of a conversation while its turn runs: how hard and how fast its agent works, and what it may
//! do alone.
//!
//! An effort and a speed reach the turn when its agent takes them on the way, or else the next one. The permissions never
//! wait: an agent that cannot change them stops, and goes on with the same turn under the new ones.

use super::{active, begin::opening, review, run::Run, switched, tell};
use crate::{asks, error::Result, store::Tx};
use agents::{Codec, Command, Out, Session};
use api::{
    TurnId,
    threads::{PermissionMode, Thread},
    turns::{Execution, StartedOn, Turn, TurnStatus},
};
use serde_json::to_value;

/// A person chose something else than what a conversation was on `before`. A turn that runs [follows](follow) once its
/// agent looks. One that waits begins with what was chosen when it was sent, but for what its agent may do alone.
pub fn chosen(tx: &mut Tx, before: &Thread, thread: &Thread) -> Result<()> {
    let is_same = (before.account_id, &before.model) == (thread.account_id, &thread.model);
    let mode_only = is_same && (&before.effort, &before.speed) == (&thread.effort, &thread.speed);
    for turn in active(tx, thread.id)? {
        let (on, runs) = (&turn.execution, turn.status == TurnStatus::Running);
        let at_work = "SELECT 1 FROM runs WHERE id = ?1 AND data ->> 'turn' = ?2";
        if runs && tx.one::<i64>(at_work, (thread.id, turn.id))?.is_some() {
            review(tx, thread.id);
        } else if on.selection_version != before.selection_version {
            // What was chosen before this was not for it either.
        } else if runs && is_same && on.frozen_selection != Some(true) {
            // Its agent is not told yet, so it starts on this.
            edit(tx, turn.id, |on| {
                (on.effort, on.speed) = (thread.effort.clone(), thread.speed.clone());
                on.permission_mode = thread.permission_mode;
            })?;
            switched::say_again(tx, turn.id, Some(thread.effort.clone()))?;
        } else if mode_only {
            edit(tx, turn.id, |on| on.permission_mode = thread.permission_mode)?;
        }
    }
    Ok(())
}

/// Has the agent of a turn go on with what the conversation has now.
pub fn follow(run: &mut Run, codec: &mut dyn Codec, tx: &mut Tx, out: &mut Out) -> Result<()> {
    let Some(turn) = run.turn.filter(|_| !run.interrupted) else { return Ok(()) };
    let (thread, on) = (tx.get::<Thread>(run.thread)?, tx.get::<Turn>(turn)?.execution);
    // Only what changes from here on: a turn that waited begins with what was chosen when it was sent.
    let wanted = (thread.effort.clone(), thread.speed.clone());
    let known = run.tuned.replace(wanted.clone()).filter(|known| *known != wanted);
    // With another model or account, all of it is for the next turn. So is it for one that was sent with its own.
    let is_near = (thread.account_id, &thread.model) == (on.account_id, &on.model);
    if let Some((effort, speed)) = known.filter(|_| is_near && on.frozen_selection != Some(true)) {
        let from = Session { effort, speed, ..run.session.clone() };
        let to = Session { effort: wanted.0, speed: wanted.1, ..from.clone() };
        codec.retune(&from, &to, out);
    }
    let mode = thread.permission_mode;
    if mode == on.permission_mode && !codec.considers() {
        return Ok(());
    }
    if !codec.allow(mode, out) {
        codec.command(Command::Interrupt, out);
        (run.interrupted, run.starts_over) = (true, true);
        return Ok(());
    }
    if codec.considers() { Ok(()) } else { allowed(run, tx, turn, Some(mode)) }
}

/// The agent has the permission mode that it was asked to have. One that does not take it stops, and goes on with it.
pub fn allowed(run: &mut Run, tx: &mut Tx, turn: TurnId, mode: Option<PermissionMode>) -> Result<()> {
    let Some(mode) = mode else {
        if !run.interrupted {
            (run.interrupted, run.starts_over, run.unwanted) = (true, true, true);
        }
        return Ok(());
    };
    run.session.permission_mode = mode;
    edit(tx, turn, |on| on.permission_mode = mode)?;
    // Its person can have chosen another one since.
    let is_last = tx.get::<Thread>(run.thread)?.permission_mode == mode;
    if is_last { asks::settle_by_mode(tx, run.thread, mode) } else { Ok(()) }
}

/// The agent took what it was asked to change to, for the turn that runs or, if that is over, for the next one.
pub fn took(run: &mut Run, tx: &mut Tx, turn: Option<TurnId>, change: impl FnOnce(&mut Session)) -> Result<()> {
    change(&mut run.session);
    let Some(turn) = turn else { return Ok(()) };
    let (effort, speed) = (run.session.effort.clone(), run.session.speed.clone());
    let change = |on: &mut Execution| {
        on.started_on.get_or_insert_with(|| StartedOn { effort: on.effort.clone(), speed: on.speed.clone() });
        (on.effort, on.speed) = (effort, speed);
    };
    edit(tx, turn, change).map(drop)
}

/// The same for an effort, where the agent was not told yet what the turn is for: it starts on it.
pub fn begins(run: &mut Run, tx: &mut Tx, turn: Option<TurnId>, effort: Option<String>) -> Result<()> {
    run.session.effort.clone_from(&effort);
    let Some(turn) = turn else { return Ok(()) };
    edit(tx, turn, |on| on.effort.clone_from(&effort))?;
    switched::say_again(tx, turn, Some(effort))
}

/// What a turn runs on changes. Once that is all the conversation has, it is the same choice.
fn edit(tx: &mut Tx, turn: TurnId, change: impl FnOnce(&mut Execution)) -> Result<Turn> {
    let thread = tx.get::<Thread>(tx.get::<Turn>(turn)?.thread_id)?;
    tx.edit(turn, |turn: &mut Turn| {
        let on = &mut turn.execution;
        change(on);
        let has = (on.account_id, &on.model, &on.effort, &on.speed, on.permission_mode);
        if has == (thread.account_id, &thread.model, &thread.effort, &thread.speed, thread.permission_mode) {
            on.selection_version = thread.selection_version;
        }
    })
}

/// The agent stopped for permissions that it only takes as it begins, and is told to go on with those.
pub fn go_on(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let thread = tx.get::<Thread>(turn.thread_id)?;
    let turn = edit(tx, turn.id, |on| on.permission_mode = thread.permission_mode)?;
    let mut command = opening(tx, &turn)?;
    if let Command::Prompt(prompt) = &mut command
        && thread.session_id.is_some()
    {
        let mode = to_value(thread.permission_mode)?;
        prompt.text = format!(
            "The user set permission mode to {}. Resume where you stopped, keeping later instructions.\n\nRequest for \
             reference:\n{}",
            mode.as_str().unwrap_or_default(),
            prompt.text
        );
    }
    tell(tx, thread.id, &command)
}
