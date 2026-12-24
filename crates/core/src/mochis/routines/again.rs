//! A routine that ran in the Boite before this one while it was here too.

use super::{arm, key};
use crate::{
    error::Result,
    mochis::{apart, facts, former::Past, schedule},
    store::Tx,
};
use api::{
    Time,
    routines::{Routine, Schedule},
};

/// What ran there does not run again here, and what a run of there came to is the last that is known of it.
pub fn again(tx: &mut Tx, there: &Routine, past: Option<Past>) -> Result<()> {
    let Some(here) = tx.find::<Routine>(there.id)? else { return Ok(()) };
    if there.last_scheduled_at > here.last_scheduled_at {
        // A moment that this core was yet to tell of is over.
        facts::untell(tx, here.agent_id, &key(here.id))?;
        past.map_or(Ok(()), |past| apart::again(tx, here.id, past))?;
    }
    let mut routine = caught_up(here.clone(), there, tx.now);
    if routine == here {
        return Ok(());
    }
    (routine.revision, routine.updated_at) = (here.revision.max(there.revision) + 1, tx.now);
    tx.put(&routine)?;
    arm(tx, &routine)
}

/// The one of here, with how it went there if that was later, and its next moment.
fn caught_up(here: Routine, there: &Routine, now: Time) -> Routine {
    let (is_same, is_later) = (here.schedule == there.schedule, there.last_scheduled_at > here.last_scheduled_at);
    let is_once = matches!(here.schedule, Schedule::Once { .. });
    let next_at = here.next_at.and_then(|next| match there.next_at {
        _ if is_once => (!is_same || !is_later).then_some(next),
        Some(other) if is_same => Some(next.max(other)),
        // It came there by another clock, or was turned off since.
        _ if there.last_scheduled_at >= Some(next) => schedule::next(&here.schedule, now),
        _ => Some(next),
    });
    let mut routine = Routine { next_at, ..here };
    if is_later {
        if routine.check == there.check {
            routine.check_seen.clone_from(&there.check_seen);
        }
        routine.last_scheduled_at = there.last_scheduled_at;
        routine.last_turn_id = there.last_turn_id;
        routine.last_outcome = there.last_outcome;
        routine.quiet_run = there.quiet_run;
    }
    routine
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn routine(schedule: &Value, next_at: Value, last: Value) -> Routine {
        serde_json::from_value(json!({ "id": "agt_routine_00000000000000000001", "revision": 1, "createdAt": 1,
            "updatedAt": 1, "agentId": "agt_profile_00000000000000000001", "name": "Ink", "prompt": "Look.",
            "enabled": true, "schedule": schedule, "nextAt": next_at, "lastTurnId": null, "lastScheduledAt": last,
            "lastOutcome": null, "check": null }))
        .unwrap()
    }

    /// When it ran last and comes next, here and there: what stands here after that.
    #[test]
    fn a_moment_that_ran_there_is_over_here() {
        let (hourly, daily) =
            (json!({ "kind": "interval", "everyMinutes": 60 }), json!({ "kind": "interval", "everyMinutes": 1440 }));
        let once = json!({ "kind": "once", "at": 500 });
        let now = Time(1_000);
        let (hour, never) = (now.0 + 3_600_000, json!(null));
        for (what, here, there, expected) in [
            (
                "it ran there",
                (&hourly, json!(500), json!(100)),
                (&hourly, json!(2_000), json!(900)),
                json!([2_000, 900]),
            ),
            (
                "it was skipped there",
                (&hourly, json!(500), json!(100)),
                (&hourly, json!(2_000), json!(100)),
                json!([2_000, 100]),
            ),
            (
                "it ran here since",
                (&hourly, json!(5_000), json!(900)),
                (&hourly, json!(500), json!(100)),
                json!([5_000, 900]),
            ),
            (
                "it came nowhere",
                (&hourly, json!(500), json!(100)),
                (&hourly, json!(500), json!(100)),
                json!([500, 100]),
            ),
            (
                "its only date came there",
                (&once, json!(500), never.clone()),
                (&once, never.clone(), json!(600)),
                json!([null, 600]),
            ),
            (
                "its only date came nowhere",
                (&once, json!(500), never.clone()),
                (&once, json!(500), never.clone()),
                json!([500, null]),
            ),
            (
                "its only date is over here",
                (&once, never.clone(), json!(500)),
                (&once, json!(500), never.clone()),
                json!([null, 500]),
            ),
            (
                "another clock",
                (&hourly, json!(500), json!(100)),
                (&daily, json!(9_000), json!(900)),
                json!([hour, 900]),
            ),
            (
                "another clock that came before",
                (&hourly, json!(950), json!(100)),
                (&daily, json!(9_000), json!(900)),
                json!([950, 900]),
            ),
            (
                "a date of here",
                (&once, json!(500), never.clone()),
                (&daily, json!(9_000), json!(900)),
                json!([500, 900]),
            ),
        ] {
            let [here, there] = [here, there].map(|(schedule, next, last)| routine(schedule, next, last));
            let once = caught_up(here, &there, now);
            assert_eq!(json!([once.next_at, once.last_scheduled_at]), expected, "{what}");
            assert_eq!(caught_up(once.clone(), &there, now), once, "{what}, twice");
        }
    }
}
