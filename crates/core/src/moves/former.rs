//! The moves of the Boite before this one. One that was done leads where it led, and a machine that asks again for what
//! came here gets the same answer. One that was under way is over: nobody goes on with it here.

use super::{Move, arrivals, nests, put, state::State};
use crate::{error::Result, store::Tx};
use api::{
    ThreadId,
    moves::{MachineMove, Notice},
    threads::Thread,
};
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
pub struct Former {
    /// What the other machine knows it by.
    id: String,
    view: MachineMove,
}

/// In the change that brings in the row of the conversation.
pub fn take_over(tx: &mut Tx, id: ThreadId, former: Option<Former>, note: Option<Notice>, why: &str) -> Result<()> {
    if note.is_some() {
        tx.edit(id, |thread: &mut Thread| thread.move_note = note)?;
    }
    let Some(Former { id: request, view }) = former else { return Ok(()) };
    let (state, to) = match view {
        MachineMove::Proposed { reason } => (State::Proposed { reason }, None),
        MachineMove::Moved { target, thread } => (State::Moved { thread }, Some(target)),
        MachineMove::Failed { target, reason } => (State::Failed { reason }, Some(target)),
        MachineMove::Waiting { target } | MachineMove::Moving { target } | MachineMove::Confirming { target, .. } => {
            (State::Failed { reason: why.into() }, Some(target))
        }
    };
    put(tx, &Move { thread: id, to, request, state, mochi: None, at: tx.now })
}

/// What was answered to a machine that sent something, under the name it has there.
pub fn answered(tx: &mut Tx, name: &str, answer: Value) -> Result<()> {
    if let Some(id) = name.strip_prefix("thread-machine-receipt:") {
        arrivals::answered(tx, id.replacen(':', "/", 1), answer)
    } else if let Some(id) = name.strip_prefix("agents:moved-in:") {
        nests::answered(tx, id.replacen(':', "/bot/", 1), answer)
    } else {
        Ok(())
    }
}
