//! What a goal and a loop have a conversation do next.

use api::{
    Time,
    activity::{Activity, ActivityKind, Course, CourseStatus},
};
use std::time::Duration;

/// How often a goal that waits for others looks whether they still work: few of them say how they ended.
const GLANCE: Duration = Duration::from_secs(30);

#[derive(Debug, PartialEq)]
pub(super) enum Next {
    Turn(ActivityKind),
    /// Look again then.
    At(Time),
    Nothing,
}

/// What a conversation does by itself at this moment. `free`: nothing runs or is planned in it. `waits`: its agent has
/// others at work, whose results come back by themselves.
pub(super) fn next(Activity { goal, r#loop: it, .. }: &Activity, now: Time, free: bool, waits: bool) -> Next {
    let is_active = |course: &Course| course.status == CourseStatus::Active;
    let run = it.as_ref().filter(|it| is_active(&it.course)).and_then(|it| it.next_run_at);
    let goal = goal.as_ref().filter(|goal| is_active(&goal.course));
    let is_held = goal.is_some_and(|goal| waits && goal.course.iterations > 0);
    match run {
        _ if !free => Next::Nothing,
        Some(at) if at <= now => Next::Turn(ActivityKind::Loop),
        _ if is_held => Next::At(run.map_or(now + GLANCE, |at| at.min(now + GLANCE))),
        _ if goal.is_some() => Next::Turn(ActivityKind::Goal),
        Some(at) => Next::At(at),
        None => Next::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::control::{begun, new_loop},
        *,
    };
    use api::activity::{Goal, NewLoop};

    fn doing(goal: Option<u32>, run: Option<i64>) -> Activity {
        let goal = goal.map(|iterations| Goal {
            objective: "win".into(),
            course: Course { iterations, ..begun() },
            dismissed: false,
            blocked: false,
            retired: false,
        });
        let new = NewLoop { prompt: "look".into(), interval_ms: 1000, max_iterations: None };
        let it = run.map(|at| new_loop(new, Time(at)).unwrap());
        Activity { goal, r#loop: it, ..Activity::default() }
    }

    #[test]
    fn what_comes_next() {
        let (goal, run) = (Next::Turn(ActivityKind::Goal), Next::Turn(ActivityKind::Loop));
        let cases = [
            (doing(None, None), true, false, Next::Nothing),
            (doing(Some(3), Some(5)), false, false, Next::Nothing),
            (doing(Some(3), None), true, false, goal),
            (doing(Some(3), None), true, true, Next::At(Time(10) + GLANCE)),
            (doing(Some(0), None), true, true, Next::Turn(ActivityKind::Goal)),
            (doing(Some(3), Some(5)), true, true, run),
            (doing(Some(3), Some(50)), true, false, Next::Turn(ActivityKind::Goal)),
            (doing(Some(3), Some(50)), true, true, Next::At(Time(50))),
            (doing(Some(3), Some(90_000)), true, true, Next::At(Time(10) + GLANCE)),
        ];
        for (activity, free, waits, expected) in cases {
            assert_eq!(next(&activity, Time(10), free, waits), expected, "{activity:?} {free} {waits}");
        }
    }
}
