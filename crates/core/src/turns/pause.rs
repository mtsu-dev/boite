//! A turn that stands still while its agent is updated. It stops right after a call, so that none is cut, and goes on
//! afterwards as the same turn.

use super::{alone::labelled, say, tell};
use crate::{
    background,
    error::Result,
    providers::updates,
    store::{Db, Tx},
};
use agents::{Command, Prompt};
use api::{
    TurnId,
    messages::{Part, Role},
    threads::{Thread, ThreadStatus},
    turns::Turn,
};

/// The document that names the turns that stop for an update or stand still, until they [go on](unpause) or end.
pub const PAUSED: &str = "paused";

/// What became of the update that a turn stood still for.
#[derive(Clone, Copy)]
pub enum Update<'a> {
    /// It is done, with the version there was and the one there is.
    Done { from: Option<&'a str>, to: Option<&'a str> },
    /// This is the version there still is.
    Failed(Option<&'a str>),
    /// Other turns take too long to stop.
    Late,
    /// The core that wanted it is gone.
    Dropped,
}

/// Whether a turn stops here for the update of its agent. Not while a person has something to answer, nor when only
/// this process knows the conversation.
pub fn begin(tx: &mut Tx, turn: TurnId) -> Result<bool> {
    let turn = tx.get::<Turn>(turn)?;
    if !updates::pauses(tx.app, &turn.execution.provider_id) {
        return Ok(false);
    }
    let thread = tx.get::<Thread>(turn.thread_id)?;
    if thread.status == ThreadStatus::Waiting || thread.is_private() || thread.session_id.is_none() {
        return Ok(false);
    }
    let mut paused = tx.document::<Vec<TurnId>>(PAUSED)?;
    paused.push(turn.id);
    tx.put_document(PAUSED, &paused)?;
    Ok(true)
}

pub fn holds(db: &Db, turn: TurnId) -> Result<bool> {
    Ok(db.document::<Vec<TurnId>>(PAUSED)?.contains(&turn))
}

/// A turn ends, or goes on.
pub fn forget(tx: &mut Tx, turn: TurnId) -> Result<()> {
    let mut paused = tx.document::<Vec<TurnId>>(PAUSED)?;
    if !paused.contains(&turn) {
        return Ok(());
    }
    paused.retain(|paused| *paused != turn);
    tx.put_document(PAUSED, &paused)
}

/// The turns that stand still for an agent. One that has yet to stop is not among them.
pub fn paused(db: &Db, provider: &str) -> Result<Vec<Turn>> {
    let filter = "WHERE status = 'running' AND provider = ?1
        AND id IN (SELECT value FROM documents, json_each(iif(json_valid(documents.data), documents.data, '{}'))
                   WHERE documents.id = ?2)
        AND NOT EXISTS (SELECT 1 FROM runs WHERE runs.data ->> 'turn' = turns.id)";
    db.rows(filter, (provider, PAUSED))
}

/// The agent of a turn stopped as it was asked to.
pub fn stand(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let (id, name) = (&turn.execution.provider_id, name(tx, turn));
    let text = format!("Paused between two tool calls while {name} updates.");
    let label = format!("Paused while {name} updates");
    say(tx, turn, Role::System, &[Part::Text(labelled(text, &label))])?;
    if !updates::is_under_way(tx.app, id) {
        return go_on(tx, turn, Update::Dropped);
    }
    tx.then(|app| app.providers.ended.notify_waiters());
    Ok(())
}

/// Has every turn that stands still for an agent go on.
pub fn unpause(tx: &mut Tx, provider: &str, update: Update) -> Result<()> {
    paused(tx, provider)?.iter().try_for_each(|turn| go_on(tx, turn, update))
}

fn go_on(tx: &mut Tx, turn: &Turn, update: Update) -> Result<()> {
    forget(tx, turn.id)?;
    let (mut text, label) = words(&name(tx, turn), update);
    say(tx, turn, Role::System, &[Part::Text(labelled(text.clone(), &label))])?;
    // What it left running may have gone with its process.
    if background::owes_loss(tx, turn.thread_id)?
        && let Some(lost) = background::say_loss(tx, turn)?
    {
        text = format!("{text}\n\n{lost}");
    }
    tell(tx, turn.thread_id, &Command::Prompt(Prompt { text, ..Prompt::default() }))
}

/// What the agent of a turn that stood still is told, and what its conversation shows.
fn words(name: &str, update: Update) -> (String, String) {
    let paused = "Boite paused this turn between two tool calls";
    let (what, how) = match update {
        Update::Done { from, to } => {
            let kept = "Your session and the results of your tool calls are kept.";
            match (from, to) {
                (from, Some(to)) if from != Some(to) => {
                    let from = from.map_or(String::new(), |from| format!(" from {from}"));
                    let how = format!("after the {name} {to} update");
                    (format!("{paused} to update {name}{from} to {to}. {kept}"), how)
                }
                (_, to) => {
                    let stays = to.map_or(String::new(), |to| format!("{name} stays on {to}. "));
                    (format!("{paused} to update {name}. {stays}{kept}"), format!("after the {name} update"))
                }
            }
        }
        Update::Failed(now) => {
            let still = now.map_or(String::new(), |now| format!("; {name} is still {now}"));
            (format!("{paused} to update {name}, and the update failed{still}."), format!("the {name} update failed"))
        }
        Update::Late => {
            let why = "but other turns are still working, so the update waits for them.";
            (format!("{paused} to update {name}, {why}"), format!("the {name} update waits for other turns"))
        }
        Update::Dropped => (
            format!("{paused} for an update of {name} that no longer waits."),
            format!("the {name} update no longer waits"),
        ),
    };
    let colon = if matches!(update, Update::Done { .. }) { "" } else { ":" };
    (format!("{what} Continue the task where you stopped."), format!("Resumed{colon} {how}"))
}

fn name(tx: &Tx, turn: &Turn) -> String {
    let id = &turn.execution.provider_id;
    tx.app.providers.get(id).map_or_else(|_| id.clone(), |provider| provider.name.clone())
}
