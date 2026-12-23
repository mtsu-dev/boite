//! What a person chooses while a turn runs: that turn takes it too, where its agent can. What the agent may do does not
//! wait for its next turn: where it cannot be told, the same turn stops and goes on under the new permissions.

use super::{active, review, run::Run, tell};
use crate::{asks, error::Result, store::Tx};
use agents::{Codec, Command, Out, Prompt, Protocol, Session};
use api::{
    TurnId,
    threads::Thread,
    turns::{Execution, Turn, TurnStatus},
};

/// The conversation was `before` until now.
pub fn change(tx: &mut Tx, before: &Thread, after: &Thread) -> Result<()> {
    let mode = after.permission_mode;
    let is_other_mode = mode != before.permission_mode;
    let is_same_agent = (after.account_id, &after.model) == (before.account_id, &before.model);
    let is_only_mode = is_same_agent && (&after.effort, &after.speed) == (&before.effort, &before.speed);
    let hears = tx.app.providers.get(&before.provider_id)?.protocol.is_some_and(Protocol::adapts_at_work);
    for mut turn in active(tx, after.id)? {
        let is_running = turn.status == TurnStatus::Running;
        let was_next = turn.execution.selection_version == before.selection_version;
        let now = &mut turn.execution;
        if is_running && is_other_mode || is_only_mode && was_next {
            now.permission_mode = mode;
        }
        if is_running && is_same_agent && was_next && hears {
            (now.effort, now.speed) = (after.effort.clone(), after.speed.clone());
        }
        if was_next && (is_only_mode || is_running && is_same_agent && hears) {
            now.selection_version = after.selection_version;
        }
        tx.put(&turn)?;
        if is_running {
            if is_other_mode && hears {
                asks::settle_by_mode(tx, after.id, mode)?;
            }
            review(tx, after.id);
        }
    }
    Ok(())
}

impl Run {
    /// Tells the agent what changed for the turn it works on.
    pub fn follow(&mut self, tx: &Tx, turn: TurnId, codec: &mut dyn Codec, out: &mut Out) -> Result<()> {
        let Execution { permission_mode, effort, speed, .. } = tx.get::<Turn>(turn)?.execution;
        let wanted = Session { permission_mode, effort, speed, ..self.session.clone() };
        if wanted == self.session {
            return Ok(());
        }
        if self.protocol.adapts_at_work() && codec.adapt(&self.session, &wanted, out) {
            self.session = wanted;
        } else if wanted.permission_mode != self.session.permission_mode {
            codec.command(Command::Interrupt, out);
            (self.interrupted, self.starts_over) = (true, true);
        }
        Ok(())
    }
}

/// The agent stopped for its new permissions, and takes the same turn up again.
pub fn go_on(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let text = "Boite stopped this turn because the person changed what you may do without asking. Your session and the \
                results of your tool calls are kept. Continue the task where you stopped.";
    tell(tx, turn.thread_id, &Command::Prompt(Prompt { text: text.into(), ..Prompt::default() }))
}
