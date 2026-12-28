//! What a person asked for can take several turns: the one that they opened, and those that the core opened after it.

use super::{Operation, Turn};
use crate::TurnId;
use std::collections::HashMap;

/// Whether the core opened a turn itself to go on with what the person asked last. The message of another agent to one at
/// rest goes on with nothing. `continuesRequest` of the contracts reads the same.
pub fn carries_on(turn: &Turn) -> bool {
    let on = &turn.execution;
    let by_itself = matches!(
        on.operation,
        Some(
            Operation::Background
                | Operation::Delegation
                | Operation::Coordination
                | Operation::Resume
                | Operation::PullRequest
        )
    );
    on.opens_request != Some(true) && (by_itself || on.automatic == Some(true))
}

/// For how many milliseconds what was asked had been worked on before each turn that goes on with it: the turns before
/// it, without those they stood on the person, and the time between two of them while something the agent had left to run
/// or an agent it sent was at work. Waiting for another person, a pull request or a restart is no work. A turn that is
/// not among them has none before it. `requestWork` of the contracts counts the same.
pub fn work_before<'a>(turns: impl IntoIterator<Item = &'a Turn>) -> HashMap<TurnId, u64> {
    // One that keeps the cache warm neither ends a request nor parts what waits across it.
    let ran = |turn: &&Turn| turn.started_at.is_some() && turn.execution.operation != Some(Operation::Keepalive);
    let mut turns: Vec<_> = turns.into_iter().filter(ran).collect();
    turns.sort_by_key(|turn| (turn.queued_at, turn.id));
    let (mut before, mut last, mut work) = (0, None, HashMap::new());
    for turn in turns {
        before = last.filter(|_| carries_on(turn)).map_or(0, |last| before + between(last, turn));
        if before > 0 {
            work.insert(turn.id, before);
        }
        last = Some(turn);
    }
    work
}

/// How long the first of two turns worked, and how long its own work went on until the second one began.
fn between(last: &Turn, turn: &Turn) -> u64 {
    let (Some(from), Some(began)) = (last.started_at, turn.started_at) else { return 0 };
    let ended = last.finished_at.unwrap_or(began).min(began);
    let worked = u64::try_from(ended.0 - from.0).unwrap_or_default();
    let is_own = matches!(turn.execution.operation, Some(Operation::Background | Operation::Delegation));
    let went_on = if is_own { u64::try_from(began.0 - ended.0).unwrap_or_default() } else { 0 };
    worked.saturating_sub(last.waited.unwrap_or_default()) + went_on
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A turn that went from one moment to another.
    fn turn(from: i64, to: impl Into<Option<i64>>, operation: Option<&str>) -> Turn {
        let turn = json!({ "id": TurnId::new(), "threadId": crate::ThreadId::new(), "status": "done", "queuedAt": from,
            "startedAt": from, "finishedAt": to.into(), "usage": null, "error": null, "execution": {
                "providerId": "echo", "accountId": crate::AccountId::new(), "model": null, "effort": null, "speed": null,
                "permissionMode": "default", "sessionId": null, "sessionGeneration": 0, "selectionVersion": 0,
                "operation": operation } });
        serde_json::from_value(turn).unwrap()
    }

    fn before(turns: &[Turn]) -> Vec<u64> {
        let work = work_before(turns.iter().rev());
        turns.iter().map(|turn| work.get(&turn.id).copied().unwrap_or_default()).collect()
    }

    #[test]
    fn a_request_is_worked_on_over_several_turns() {
        // Its own work goes on between them, whatever keeps the cache warm meanwhile.
        let own = [turn(0, 10, None), turn(20, 21, Some("keepalive")), turn(50, 70, Some("delegation"))];
        assert_eq!(before(&own), [0, 0, 50]);
        // A review comes when it comes.
        assert_eq!(before(&[turn(0, 10, None), turn(900, 910, Some("pull-request"))]), [0, 10]);
        let three = [turn(0, 10, None), turn(10, 30, Some("background")), turn(40, 45, Some("resume"))];
        assert_eq!(before(&three), [0, 10, 30]);
        assert_eq!(before(&[turn(0, 10, None), turn(20, 30, None)]), [0, 0], "the person asks something else");
    }

    #[test]
    fn what_a_request_stood_on_the_person_is_no_work() {
        let mut first = turn(0, 100, None);
        first.waited = Some(80);
        assert_eq!(before(&[first.clone(), turn(100, 110, Some("background"))]), [0, 20]);
        // Clocks can disagree.
        first.waited = Some(500);
        assert_eq!(before(&[first, turn(100, 110, Some("background"))]), [0, 0]);
    }

    #[test]
    fn some_turns_open_a_request_or_ran_never() {
        let mut opens = turn(20, 30, Some("coordination"));
        opens.execution.opens_request = Some(true);
        assert_eq!(before(&[turn(0, 10, None), opens]), [0, 0]);
        let mut compacts = turn(20, 30, Some("compact"));
        compacts.execution.automatic = Some(true);
        assert_eq!(before(&[turn(0, 10, None), compacts]), [0, 10]);
        let mut waits = turn(20, None, Some("background"));
        waits.started_at = None;
        let last = turn(30, None, Some("background"));
        assert_eq!(before(&[turn(0, None, None), waits, last]), [0, 0, 30], "it goes on where the one before is");
    }
}
