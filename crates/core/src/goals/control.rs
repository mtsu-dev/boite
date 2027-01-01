//! What a person does with a goal or a loop: sets it, pauses it, has it go on, takes it away.

use super::{KINDS, due, keep, set_by, since, written_for};
use crate::{
    error::{Error, Result, refuse},
    moves, origin,
    store::Tx,
    tasks::{activity, save},
    turns,
};
use api::{
    ThreadId, Time,
    activity::{
        Activity, ActivityKind, ActivityTurn, Control, ControlParams, Controls, Course, CourseStatus, Goal, Loop,
        NewGoal, NewLoop, SetActivityParams,
    },
    composer::Choice,
    messages::SentFrom,
    threads::Thread,
};

const DAY: u64 = 24 * 60 * 60 * 1000;
pub(super) const RETIRED: &str = "Reviewed goals were removed. Remove this goal or start a new /goal.";

pub fn set(tx: &mut Tx, asked: SetActivityParams) -> Result<Activity> {
    let from = origin::script(tx);
    set_on(tx, asked, None, from)
}

/// Sets what a person wrote for a `choice` of theirs: all its turns run on that, whatever the conversation is on by then.
pub fn set_on(
    tx: &mut Tx,
    asked: SetActivityParams,
    choice: Option<&Choice>,
    from: Option<SentFrom>,
) -> Result<Activity> {
    let SetActivityParams { thread_id: id, goal, r#loop: repeated, attachments } = asked;
    let thread = tx.get::<Thread>(id)?;
    if thread.archived {
        refuse!(
            { "says": "archived-goal", "field": "archived", "expected": false },
            "This conversation is archived. Bring it back to give it a goal or a loop."
        );
    }
    moves::refuse_locked(&thread)?;
    let mut now = activity(tx, id)?;
    let said = [goal.is_some(), repeated.is_some()];
    let new = [goal.as_ref().is_some_and(Option::is_some), repeated.as_ref().is_some_and(Option::is_some)];
    if !attachments.is_empty() && new[0] == new[1] {
        return Err(Error::Invalid("attachments: expected exactly one new goal or one new loop to go with".into()));
    }
    // What it was written for has to see them, not what the conversation is on.
    let on = choice.cloned().map_or_else(
        || thread.clone(),
        |Choice { provider_id, account_id, model, .. }| Thread { provider_id, account_id, model, ..thread.clone() },
    );
    turns::check_images(tx, &on, &attachments)?;
    if let Some(goal) = goal {
        now.goal = goal.map(|goal| new_goal(goal, now.goal.is_some())).transpose()?;
        tx.put_document(&since(id), &0)?;
    }
    if let Some(repeated) = repeated {
        now.r#loop = repeated.map(|it| new_loop(it, tx.now)).transpose()?;
    }
    for ((kind, new), _) in KINDS.into_iter().zip(new).zip(said).filter(|(_, is_said)| *is_said) {
        keep(tx, kind, id, if new { &attachments } else { &[] })?;
        tx.put_document(&written_for(kind, id), &choice)?;
        tx.put_document(&set_by(kind, id), &from.as_ref().filter(|from| origin::is_script(from)))?;
    }
    save(tx, id, now)?;
    if new.contains(&true) {
        comes_next(tx, id)?;
    }
    due(tx, id)?;
    activity(tx, id)
}

/// A person set it going: it comes next, not another try at what failed.
fn comes_next(tx: &mut Tx, id: ThreadId) -> Result<()> {
    if turns::is_after_error(tx, &tx.get(id)?)? { turns::give_up(tx, id) } else { Ok(()) }
}

fn new_goal(NewGoal { objective, only_if_missing, review }: NewGoal, has_one: bool) -> Result<Goal> {
    if review {
        refuse!(
            { "says": "goal-review", "field": "goal.review", "expected": "absent or false" },
            "Reviewed goals were removed. Start a plain /goal instead."
        );
    }
    if only_if_missing && has_one {
        refuse!({ "says": "goal-exists" }, "This conversation already has a goal. Open it to review the goal.");
    }
    let objective = objective.trim().to_string();
    if objective.is_empty() {
        refuse!("goal.objective must be non-empty text");
    }
    Ok(Goal { objective, course: begun(), dismissed: false, blocked: false, retired: false })
}

pub fn new_loop(NewLoop { prompt, interval_ms, max_iterations }: NewLoop, now: Time) -> Result<Loop> {
    let prompt = prompt.trim().to_string();
    if prompt.is_empty() {
        refuse!("loop.prompt must be non-empty text");
    }
    if max_iterations.is_some_and(|most| !(1..=1000).contains(&most)) {
        refuse!("loop.maxIterations must be an integer from 1 to 1000");
    }
    if !(1000..=DAY).contains(&interval_ms) && (interval_ms != 0 || max_iterations.is_none()) {
        refuse!("loop.intervalMs must be from 1000 to 86400000, or 0 with maxIterations");
    }
    Ok(Loop { prompt, interval_ms, max_iterations, course: begun(), next_run_at: Some(now), history: vec![] })
}

pub fn begun() -> Course {
    Course { status: CourseStatus::Active, iterations: 0, error: None }
}

pub fn is_over(it: &Loop) -> bool {
    it.max_iterations.is_some_and(|most| it.course.iterations >= most)
}

pub fn control(tx: &mut Tx, ControlParams { thread_id: id, kind, action }: ControlParams) -> Result<Activity> {
    let mut now = activity(tx, id)?;
    let is_over = now.r#loop.as_ref().is_some_and(is_over);
    let is_retired = now.goal.as_ref().is_some_and(|goal| goal.retired);
    let Some(course) = now.course(kind) else {
        match kind {
            ActivityKind::Goal => refuse!({ "says": "goal-none" }, "This conversation has no goal."),
            ActivityKind::Loop => refuse!({ "says": "loop-none" }, "This conversation has no loop."),
        }
    };
    let iteration = course.iterations;
    match (action, kind) {
        (Control::Pause, _) if course.status == CourseStatus::Complete => refuse!(
            { "says": "activity-complete" },
            "It is complete: nothing to pause."
        ),
        (Control::Pause, _) => (course.status, course.error) = (CourseStatus::Paused, None),
        (Control::Resume, _) if tx.get::<Thread>(id)?.archived => refuse!(
            { "says": "archived-resume", "field": "archived", "expected": false },
            "This conversation is archived. Bring it back to go on."
        ),
        (Control::Resume, ActivityKind::Goal) if is_retired => refuse!({ "reason": "retired" }, "{RETIRED}"),
        (Control::Resume, ActivityKind::Loop) if is_over => {
            refuse!({ "says": "loop-finished" }, "This loop has finished all its iterations. Start a new one.")
        }
        (Control::Resume, _) => {
            (course.status, course.error) = (CourseStatus::Active, None);
            if kind == ActivityKind::Goal {
                tx.put_document(&since(id), &iteration)?;
            }
        }
        (Control::Complete, ActivityKind::Loop) => refuse!("action: only a goal can be completed"),
        (Control::Complete, _) => (course.status, course.error) = (CourseStatus::Complete, None),
        (Control::Remove, ActivityKind::Goal) => now.goal = None,
        (Control::Remove, ActivityKind::Loop) => now.r#loop = None,
    }
    if let Some(goal) = now.goal.as_mut().filter(|_| kind == ActivityKind::Goal) {
        (goal.blocked, goal.dismissed) = (false, false);
    }
    if let Some(it) = now.r#loop.as_mut().filter(|_| kind == ActivityKind::Loop) {
        it.next_run_at = (it.course.status == CourseStatus::Active).then_some(tx.now);
    }
    save(tx, id, now)?;
    if matches!(action, Control::Remove | Control::Complete) {
        keep(tx, kind, id, &[])?;
    }
    if action == Control::Remove {
        turns::stop_own(tx, id, ActivityTurn { kind, iteration })?;
    }
    if action == Control::Resume {
        comes_next(tx, id)?;
    }
    due(tx, id)?;
    activity(tx, id)
}

/// What a row says of them.
pub fn controls(Activity { goal, r#loop: it, .. }: &Activity) -> Option<Controls> {
    let goal = goal.as_ref().filter(|goal| !goal.blocked).map(|goal| goal.course.status);
    let it = it.as_ref().filter(|it| it.course.status == CourseStatus::Active || !is_over(it));
    let (goal, r#loop) = (goal, it.map(|it| it.course.status));
    let shown = |status: &CourseStatus| *status != CourseStatus::Complete;
    let controls = Controls { goal: goal.filter(shown), r#loop: r#loop.filter(shown) };
    (controls.goal.is_some() || controls.r#loop.is_some()).then_some(controls)
}
