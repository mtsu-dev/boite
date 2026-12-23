//! What a turn runs on that the one before it did not: another model, account or agent. It is said on the turn, so no
//! agent reads it.

use crate::{error::Result, messages, store::Tx};
use api::{
    TurnId,
    accounts::Account,
    turns::{Execution, Operation, Side, StartedOn, Switch, Switched, Turn},
};

/// What changed since the last turn that started, for one that is about to.
pub fn since(tx: &Tx, turn: &Turn) -> Result<Option<Switch>> {
    // One that keeps the provider's memory warm says nothing.
    let last = "WHERE thread = ?1 AND data ->> 'startedAt' IS NOT NULL AND id <> ?2
                AND coalesce(data ->> '$.execution.operation', '') <> 'keepalive' ORDER BY queued DESC, rowid DESC LIMIT 1";
    let Some(before) = tx.rows::<Turn>(last, (turn.thread_id, turn.id))?.pop() else { return Ok(None) };
    if turn.execution.operation == Some(Operation::Keepalive) || parts(&before.execution) == parts(&turn.execution) {
        return Ok(None);
    }
    let (from, to) = (side(tx, &before.execution)?, side(tx, &turn.execution)?);
    let handover = if from.account_id == to.account_id { None } else { messages::handover(tx, turn.id)? };
    Ok(Some(Switch { from, to, handover }))
}

/// The same once more for a turn that runs, for whoever read already what it started on.
pub fn say_again(tx: &mut Tx, turn: TurnId, effort: Option<Option<String>>) -> Result<()> {
    let switched = since(tx, &tx.get(turn)?)?;
    let turn = tx.edit(turn, |turn: &mut Turn| turn.switched = switched)?;
    tx.emit(&Switched { thread_id: turn.thread_id, turn_id: turn.id, switched: turn.switched, effort });
    Ok(())
}

fn parts(on: &Execution) -> impl PartialEq {
    (on.provider_id.clone(), on.account_id, on.model.clone(), stated(on))
}

/// The conversation said once what a turn is on. What changed on the way is said by the next one.
fn stated(on: &Execution) -> StartedOn {
    on.started_on.clone().unwrap_or_else(|| StartedOn { effort: on.effort.clone(), speed: on.speed.clone() })
}

fn side(tx: &Tx, on: &Execution) -> Result<Side> {
    let StartedOn { effort, speed } = stated(on);
    Ok(Side {
        provider_id: on.provider_id.clone(),
        account_id: on.account_id,
        model: on.model.clone(),
        effort,
        speed,
        account: tx.find::<Account>(on.account_id)?.map(|account| account.label).unwrap_or_default(),
    })
}
