//! The moves of the Boite before this one. One that was done leads where it led, and a machine that asks again for what
//! came here gets the same answer. One that was under way is over, unless this core is what that Boite became.

use super::{
    Answer, Move,
    arrivals::{self, Stage},
    brain::Manifest,
    put,
    state::State,
};
use crate::{error::Result, group, store::Tx};
use api::{MochiId, ThreadId, moves::Notice, threads::Thread};
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
pub struct Former {
    /// What the other machine knows it by.
    id: String,
    view: State,
    /// The one that goes with all it has, and not its conversation alone.
    mochi: Option<MochiId>,
}

/// In the change that brings in the row of the conversation.
pub fn take_over(
    tx: &mut Tx,
    id: ThreadId,
    former: Option<Former>,
    note: Option<Notice>,
    why: Option<&str>,
) -> Result<()> {
    if note.is_some() {
        tx.edit(id, |thread: &mut Thread| thread.move_note = note)?;
    }
    let Some(Former { id: request, mut view, mochi }) = former else { return Ok(()) };
    // Where a mochi goes was kept without a name.
    if let State::Waiting { target } = &mut view
        && target.machine.is_empty()
    {
        target.machine = group::member(tx, &target.core_id).map(|member| member.card.name).unwrap_or_default();
    }
    let state = match (view, why) {
        (State::Waiting { target } | State::Moving { target } | State::Confirming { target, .. }, Some(why)) => {
            State::Failed { target, reason: why.into() }
        }
        (state, _) => state,
    };
    put(tx, &Move { thread: id, request, state, mochi, at: tx.now, again: None })
}

/// What was answered to a machine that sent something, under the name it has there. What a mochi was made of is not
/// known here, so all of it is new if that machine asks again.
pub fn answered(tx: &mut Tx, name: &str, answer: Value) -> Result<()> {
    let (id, stage) = if let Some(id) = name.strip_prefix("thread-machine-receipt:") {
        let stage = match serde_json::from_value(answer)? {
            Answer::Thread { thread } => Stage::Here { thread },
            Answer::Refused { refused } => Stage::Refused { reason: refused },
            _ => return Ok(()),
        };
        (id.replacen(':', "/", 1), stage)
    } else if let Some(id) = name.strip_prefix("agents:moved-in:") {
        let receipt = serde_json::from_value(answer)?;
        (id.replacen(':', "/bot/", 1), Stage::Lives { receipt, before: None, list: Manifest::default() })
    } else {
        return Ok(());
    };
    arrivals::put(tx, &id, stage)
}
