//! What a person changes of a conversation while its turn runs: how hard and how fast its agent works, and what it may
//! do alone. An agent that cannot move there stops, and goes on with the same turn.

use super::{active, review, run::Run, tell};
use crate::{asks, error::Result, messages, store::Tx};
use agents::{Codec, Command, Out, Prompt, Session};
use api::{
    TurnId,
    threads::Thread,
    turns::{Began, Execution, Turn, TurnStatus},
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
        (run.interrupted, run.starts_over) = (true, true);
        return Ok(());
    }
    run.session.permission_mode = mode;
    edit(tx, turn, |on| on.permission_mode = mode)?;
    asks::settle_by_mode(tx, thread.id, mode)
}

/// The conversation was `before` until now. The turn that runs [follows](follow) once its agent looks. One that waits
/// begins with what was chosen when it was sent, but for what its agent may do alone, if nothing else changed since.
pub fn change(tx: &mut Tx, before: &Thread, after: &Thread) -> Result<()> {
    let runs_on =
        |thread: &Thread| (thread.account_id, thread.model.clone(), thread.effort.clone(), thread.speed.clone());
    let is_only_mode = runs_on(before) == runs_on(after);
    for turn in active(tx, after.id)? {
        let was_next = turn.execution.selection_version == before.selection_version;
        if turn.status == TurnStatus::Queued && is_only_mode && was_next {
            edit(tx, turn.id, |on| on.permission_mode = after.permission_mode)?;
        }
    }
    review(tx, after.id);
    Ok(())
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
pub fn go_on(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let mode = tx.get::<Thread>(turn.thread_id)?.permission_mode;
    edit(tx, turn.id, |on| on.permission_mode = mode)?;
    let (request, _) = messages::prompt(tx, turn.id)?;
    let mode = to_value(mode)?;
    let text = format!(
        "The user set permission mode to {}. Resume where you stopped, keeping later instructions.\n\nRequest for \
         reference:\n{request}",
        mode.as_str().unwrap_or_default()
    );
    tell(tx, turn.thread_id, &Command::Prompt(Prompt { text, ..Prompt::default() }))
}
