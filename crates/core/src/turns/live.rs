//! What a person changes of a conversation while its turn runs: how hard and how fast its agent works, and what it may
//! do alone. An agent that cannot move there stops, and goes on with the same turn.

use super::{active, ends, run::Run, tell};
use crate::{asks, error::Result, messages, store::Tx};
use agents::{Codec, Command, Out, Prompt, Session};
use api::{
    TurnId,
    threads::{PermissionMode, Thread},
    turns::{Began, Execution, Turn, TurnStatus, Usage},
};
use serde_json::to_value;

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
    if mode == on.permission_mode {
        return Ok(());
    }
    if !codec.allow(mode, out) {
        codec.command(Command::Interrupt, out);
        (run.interrupted, run.moves) = (true, true);
        return Ok(());
    }
    run.session.permission_mode = mode;
    edit(tx, turn, |on| on.permission_mode = mode)?;
    match mode {
        PermissionMode::Yolo | PermissionMode::BypassPermissions => asks::settle_all(tx, thread.id, true),
        PermissionMode::Plan | PermissionMode::DontAsk => asks::settle_all(tx, thread.id, false),
        PermissionMode::Default | PermissionMode::AcceptEdits => Ok(()),
    }
}

/// A person chose what the agent may do alone: that goes for what already waits to begin, too.
pub fn permit(tx: &mut Tx, thread: &Thread) -> Result<()> {
    let waiting = active(tx, thread.id)?.into_iter().filter(|turn| turn.status == TurnStatus::Queued);
    waiting.into_iter().try_for_each(|turn| edit(tx, turn.id, |on| on.permission_mode = thread.permission_mode))
}

/// The agent took what it was asked to change to.
pub fn took(run: &mut Run, tx: &mut Tx, turn: TurnId, change: impl FnOnce(&mut Session)) -> Result<()> {
    change(&mut run.session);
    let (effort, speed) = (run.session.effort.clone(), run.session.speed.clone());
    edit(tx, turn, |on| {
        on.started_on.get_or_insert_with(|| Began { effort: on.effort.clone(), speed: on.speed.clone() });
        (on.effort, on.speed) = (effort, speed);
    })
}

/// What a turn runs on changes. Once that is all the conversation has, it is the same choice.
fn edit(tx: &mut Tx, turn: TurnId, change: impl FnOnce(&mut Execution)) -> Result<()> {
    let thread = tx.get::<Thread>(tx.get::<Turn>(turn)?.thread_id)?;
    let turn = tx.edit(turn, |turn: &mut Turn| {
        let on = &mut turn.execution;
        change(on);
        let has = (on.account_id, &on.model, &on.effort, &on.speed, on.permission_mode);
        if has == (thread.account_id, &thread.model, &thread.effort, &thread.speed, thread.permission_mode) {
            on.selection_version = thread.selection_version;
        }
    });
    turn.map(drop)
}

/// The agent stopped for a mode that it only takes as it begins: it is told to go on, with that one.
pub fn go_on(tx: &mut Tx, turn: TurnId, usage: Option<Usage>) -> Result<()> {
    let turn = ends::count(tx, turn, usage)?;
    let mode = tx.get::<Thread>(turn.thread_id)?.permission_mode;
    edit(tx, turn.id, |on| on.permission_mode = mode)?;
    ends::leave_open(tx, &turn)?;
    let (request, _) = messages::prompt(tx, turn.id)?;
    let mode = to_value(mode)?;
    let text = format!(
        "The user set permission mode to {}. Resume where you stopped, keeping later instructions.\n\nRequest for \
         reference:\n{request}",
        mode.as_str().unwrap_or_default()
    );
    tell(tx, turn.thread_id, &Command::Prompt(Prompt { text, ..Prompt::default() }))
}
