//! A turn that stands still while its agent is updated. It stops right after a call, so that none is cut, and goes on
//! afterwards as the same turn.

use super::{alone::labelled, say, tell};
use crate::{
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
    /// It is done. This is the version there is now, when it is another.
    Done(Option<&'a str>),
    Failed,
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
    let filter = "WHERE status = 'running' AND data ->> '$.execution.providerId' = ?1
        AND id IN (SELECT value FROM documents, json_each(documents.data) WHERE documents.id = ?2)
        AND NOT EXISTS (SELECT 1 FROM runs WHERE runs.data ->> 'turn' = turns.id)";
    db.rows(filter, (provider, PAUSED))
}

/// The agent of a turn stopped as it was asked to.
pub fn stand(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let (id, name) = (&turn.execution.provider_id, name(tx, turn));
    let text = format!("Paused between two tool calls while {name} updates.");
    let label = format!("Paused while {name} updates");
    say(tx, turn, Role::System, &[Part::Text(labelled(text, &label))])?;
    if !updates::is_held(tx.app, id) {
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
    let name = name(tx, turn);
    let (how, label) = match update {
        Update::Done(Some(version)) => (format!(" to {version}"), format!("Resumed after the {name} {version} update")),
        Update::Done(None) => (String::new(), format!("Resumed after the {name} update")),
        Update::Failed => (", and the update failed".into(), format!("Resumed: the {name} update failed")),
        Update::Late => {
            (", which waits for other turns first".into(), format!("Resumed: the {name} update waits for other turns"))
        }
        Update::Dropped => (", which no longer waits".into(), format!("Resumed: the {name} update no longer waits")),
    };
    let text = format!(
        "Boite paused this turn between two tool calls to update {name}{how}. Your session and the results of your tool \
         calls are kept. Continue the task where you stopped."
    );
    say(tx, turn, Role::System, &[Part::Text(labelled(text.clone(), &label))])?;
    tell(tx, turn.thread_id, &Command::Prompt(Prompt { text, ..Prompt::default() }))
}

fn name(tx: &Tx, turn: &Turn) -> String {
    let id = &turn.execution.provider_id;
    tx.app.providers.get(id).map_or_else(|_| id.clone(), |provider| provider.name.clone())
}
