//! What the run makes of what a machine says of a child.

use super::REASON;
use crate::{
    team::far::{Away, wire::State},
    words::start,
    workflows::advance::End,
};
use api::{
    TurnId,
    team::FolderState,
    threads::{BackgroundWait, Thread, ThreadStatus},
    turns::{Turn, TurnStatus, Usage},
    workflows::{Instance, Ledger, Shape, Spent},
};

/// What is to be done about what a machine says of a child.
pub enum Say {
    Nothing,
    End(End),
    /// Its turn is over, or could be: that is in what it answered.
    Read {
        turn: TurnId,
        early: bool,
    },
    /// The result that it already gave is the one of the step.
    Take,
}

/// Judges an execution at work by what its machine last said.
pub fn say(
    one: &Instance,
    shape: Option<&Shape>,
    state: &State,
    thread: &Thread,
    cut: Option<&(TurnId, String)>,
) -> Say {
    let Some(there) = &one.machine else { return Say::Nothing };
    let failed = |why: String| Say::End(End::Failed(start(&why, REASON)));
    let Some(turn) = &state.last_turn else {
        return if thread.status == ThreadStatus::Error {
            failed(format!("the subagent on {} could not start its first turn", there.name))
        } else {
            Say::Nothing
        };
    };
    let goes_on = turn.finished_at.is_none() || state.restarting || thread.retry.is_some();
    if goes_on || Some(turn.id) == there.turn_id || there.correction.is_some() {
        return Say::Nothing;
    }
    // One in a worktree of its own ends once that is looked after, so that the run can name what to merge.
    let is_left = state.worktree.as_ref().is_none_or(|own| own.state != FolderState::Active || own.error.is_some());
    if there.accepted.is_some() {
        return if is_left { Say::Take } else { Say::Nothing };
    }
    match &thread.background_wait {
        Some(BackgroundWait::Waiting { .. }) if turn.status == TurnStatus::Done && shape.is_some() => {
            return Say::Read { turn: turn.id, early: true };
        }
        Some(BackgroundWait::Waiting { .. }) => return Say::Nothing,
        _ if let Some((_, why)) = cut.filter(|(id, _)| *id == turn.id) => return failed(why.clone()),
        Some(BackgroundWait::Interrupted { r#for, reason, .. }) => {
            let words = reason.words();
            return failed(format!("Its last message was a checkpoint, not its final result: {} {words}", r#for));
        }
        None => {}
    }
    match turn.status {
        _ if !is_left => Say::Nothing,
        TurnStatus::Stopped => Say::End(End::Stopped),
        TurnStatus::Error => failed(turn.error.clone().unwrap_or_else(|| "The turn failed".into())),
        TurnStatus::Done | TurnStatus::Queued | TurnStatus::Running => Say::Read { turn: turn.id, early: false },
    }
}

/// What a turn used that counts for the step: any while it is at work, and after that only the one it ended on.
pub fn used(one: &Instance, away: &Away, state: &State, is_at_work: bool, is_stopped: bool) -> Option<(TurnId, Usage)> {
    let halted = away.work.as_ref().and_then(|work| work.halted).filter(|_| is_stopped);
    if let (false, Some((seq, _)), Some(ended)) = (is_at_work, halted, &state.workflow_stop)
        && ended.seq == seq
    {
        return ended.turn.finished_at.and(ended.turn.usage).map(|usage| (ended.turn.id, usage));
    }
    let Turn { id, usage, finished_at, .. } = state.last_turn.as_ref()?;
    let is_its_own = one.machine.as_ref().is_some_and(|there| there.turn_id == Some(*id))
        || halted.is_some_and(|(_, turn)| turn == Some(*id));
    if !is_at_work && !is_its_own {
        return None;
    }
    finished_at.and(*usage).map(|usage| (*id, usage))
}

/// A machine may say again what a turn used, and may have it changed.
pub fn measure(one: &mut Instance, id: TurnId, usage: Usage) {
    let Some(there) = &mut one.machine else { return };
    let ledger = there.usage_ledger.get_or_insert_with(|| Ledger { prior: one.usage, turns: vec![] });
    match ledger.turns.iter_mut().find(|spent| spent.id == id) {
        Some(spent) => spent.usage = usage,
        None => ledger.turns.push(Spent { id, usage }),
    }
    one.usage = ledger.prior.into_iter().chain(ledger.turns.iter().map(|spent| spent.usage)).reduce(|a, b| a + b);
}
