//! Goals and loops: turns a conversation starts by itself, until its agent has reached what was asked, or for as long as
//! a person wants them.
//!
//! What comes [next] is decided in one place, asked again after every turn, every change of a goal or a loop, the end of
//! what the agent left running, and when a [timer](Timer::Activity) says so.

mod words;

pub use words::{task, told};

use crate::{
    attachments, background, council,
    error::{Result, refuse},
    messages, moves,
    router::Routes,
    store::{Db, Tx},
    tasks::{activity, are_done, save},
    team, threads,
    timers::{self, Timer},
    turns,
};
use api::{
    ThreadId, Time,
    activity::{
        Activity, ActivityKind, ActivityTurn, Control, ControlActivity, ControlParams, Controls, Course, CourseStatus,
        Goal, Iteration, IterationStatus, Loop, NewGoal, NewLoop, SetActivity, SetActivityParams,
    },
    messages::Attachment,
    threads::{BackgroundKind, Thread},
    turns::{Operation, Turn, TurnStatus},
};
use std::time::Duration;
use words::{BLOCKED, REACHED, is_command, last_line, summary, typed};

/// After a turn, the prompt a person has ready comes first.
const PAUSE: Duration = Duration::from_millis(250);
/// An agent that never says it is done would go on for ever.
const SILENT: u32 = 20;
/// How many turns of a loop are remembered.
const KEPT: usize = 50;
const DAY: u64 = 24 * 60 * 60 * 1000;

const KINDS: [ActivityKind; 2] = [ActivityKind::Goal, ActivityKind::Loop];
const STOPPED: &str = "Turn stopped. Resume to continue.";
const RESTARTED: &str = "Core restarted. Resume to continue.";

pub fn routes(routes: &mut Routes) {
    routes.write_after::<SetActivity>(|app, asked| attachments::settle(app, &mut asked.attachments, &[]), set);
    routes.write::<ControlActivity>(control);
}

fn files(kind: ActivityKind, thread: ThreadId) -> String {
    match kind {
        ActivityKind::Goal => format!("goal-files/{thread}"),
        ActivityKind::Loop => format!("loop-files/{thread}"),
    }
}

/// Keeps the files that go with the first turn of a goal or a loop until it begins.
fn keep(tx: &mut Tx, kind: ActivityKind, thread: ThreadId, with: &[Attachment]) -> Result<()> {
    let name = files(kind, thread);
    attachments::hold_all(tx, &name, &with.iter().map(|file| attachments::id_in(&file.data)).collect())?;
    if with.is_empty() {
        return tx.execute("DELETE FROM documents WHERE id = ?1", [name]).map(drop);
    }
    tx.put_document(&name, &with)
}

/// How far its goal was when it was last set going.
fn since(thread: ThreadId) -> String {
    format!("goal-since/{thread}")
}

pub fn set(tx: &mut Tx, asked: SetActivityParams) -> Result<Activity> {
    let SetActivityParams { thread_id: id, goal, r#loop: repeated, attachments } = asked;
    let thread = tx.get::<Thread>(id)?;
    if thread.archived {
        refuse!("This conversation is archived. Bring it back to give it a goal or a loop.");
    }
    moves::refuse_locked(&thread)?;
    let mut now = activity(tx, id)?;
    let new = [goal.as_ref().is_some_and(Option::is_some), repeated.as_ref().is_some_and(Option::is_some)];
    if !attachments.is_empty() && new[0] == new[1] {
        refuse!("Files go with one new goal or one new loop.");
    }
    if let Some(goal) = goal {
        now.goal = goal.map(|goal| new_goal(goal, now.goal.is_some())).transpose()?;
        tx.put_document(&since(id), &0)?;
    }
    if let Some(repeated) = repeated {
        now.r#loop = repeated.map(|it| new_loop(it, tx.now)).transpose()?;
    }
    for (kind, _) in KINDS.into_iter().zip(new).filter(|(_, new)| *new) {
        keep(tx, kind, id, &attachments)?;
    }
    save(tx, id, now)?;
    due(tx, id)?;
    activity(tx, id)
}

fn new_goal(NewGoal { objective, only_if_missing }: NewGoal, has_one: bool) -> Result<Goal> {
    if only_if_missing && has_one {
        refuse!("This conversation already has a goal. Open it to review the goal.");
    }
    let objective = objective.trim().to_string();
    if objective.is_empty() {
        refuse!("A goal needs a text.");
    }
    Ok(Goal { objective, course: begun(), dismissed: false, blocked: false })
}

fn new_loop(NewLoop { prompt, interval_ms, max_iterations }: NewLoop, now: Time) -> Result<Loop> {
    let prompt = prompt.trim().to_string();
    if prompt.is_empty() {
        refuse!("A loop needs a prompt.");
    }
    if max_iterations.is_some_and(|most| !(1..=1000).contains(&most)) {
        refuse!("A loop runs 1 to 1000 times.");
    }
    if !(1000..=DAY).contains(&interval_ms) && (interval_ms != 0 || max_iterations.is_none()) {
        refuse!("A loop waits between a second and a day, or not at all when it has a number of times.");
    }
    Ok(Loop { prompt, interval_ms, max_iterations, course: begun(), next_run_at: Some(now), history: vec![] })
}

fn begun() -> Course {
    Course { status: CourseStatus::Active, iterations: 0, error: None }
}

fn is_over(it: &Loop) -> bool {
    it.max_iterations.is_some_and(|most| it.course.iterations >= most)
}

fn control(tx: &mut Tx, ControlParams { thread_id: id, kind, action }: ControlParams) -> Result<Activity> {
    let mut now = activity(tx, id)?;
    let is_over = now.r#loop.as_ref().is_some_and(is_over);
    let Some(course) = now.course(kind) else {
        match kind {
            ActivityKind::Goal => refuse!("This conversation has no goal."),
            ActivityKind::Loop => refuse!("This conversation has no loop."),
        }
    };
    let iteration = course.iterations;
    match (action, kind) {
        (Control::Pause, _) if course.status == CourseStatus::Complete => refuse!("It is complete: nothing to pause."),
        (Control::Pause, _) => (course.status, course.error) = (CourseStatus::Paused, None),
        (Control::Resume, _) if tx.get::<Thread>(id)?.archived => {
            refuse!("This conversation is archived. Bring it back to go on.")
        }
        (Control::Resume, ActivityKind::Loop) if is_over => {
            refuse!("This loop has finished all its iterations. Start a new one.")
        }
        (Control::Resume, _) => {
            (course.status, course.error) = (CourseStatus::Active, None);
            tx.put_document(&since(id), &iteration)?;
        }
        (Control::Complete, ActivityKind::Loop) => refuse!("Only a goal can be completed."),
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
    if action == Control::Remove {
        keep(tx, kind, id, &[])?;
        turns::stop_own(tx, id, ActivityTurn { kind, iteration })?;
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

#[derive(Debug, PartialEq)]
enum Next {
    Turn(ActivityKind),
    /// Look again then.
    At(Time),
    Nothing,
}

/// What a conversation does by itself at this moment. `free`: nothing runs or is planned in it. `waits`: its agent has
/// others at work, whose results come back by themselves.
fn next(Activity { goal, r#loop: it, .. }: &Activity, now: Time, free: bool, waits: bool) -> Next {
    let is_active = |course: &Course| course.status == CourseStatus::Active;
    let run = it.as_ref().filter(|it| is_active(&it.course)).and_then(|it| it.next_run_at);
    let goal = goal.as_ref().filter(|goal| is_active(&goal.course) && !(waits && goal.course.iterations > 0));
    match run {
        _ if !free => Next::Nothing,
        Some(at) if at <= now => Next::Turn(ActivityKind::Loop),
        _ if goal.is_some() => Next::Turn(ActivityKind::Goal),
        Some(at) => Next::At(at),
        None => Next::Nothing,
    }
}

/// Asks what comes [next], and does it.
pub fn due(tx: &mut Tx, id: ThreadId) -> Result<()> {
    let Some(thread) = tx.find::<Thread>(id)? else { return Ok(()) };
    let now = activity(tx, id)?;
    let free = !thread.archived && !moves::is_held(tx, id)? && thread.retry.is_none() && !threads::is_busy(tx, id)?;
    let others = [BackgroundKind::Agent, BackgroundKind::Workflow];
    let waits = team::others_work(tx, id, &[])?
        || council::has_round(tx, id)?
        || background::running(tx, id)?.iter().any(|record| others.contains(&record.task.kind));
    match next(&now, tx.now, free, waits) {
        Next::Turn(kind) => start(tx, &thread, now, kind),
        Next::At(at) => timers::set(tx, &Timer::Activity(id), at),
        Next::Nothing => Ok(()),
    }
}

/// Has [`due`] ask in a moment.
pub fn look(tx: &mut Tx, id: ThreadId) -> Result<()> {
    let mut now = activity(tx, id)?;
    if KINDS.into_iter().any(|kind| now.course(kind).is_some_and(|course| course.status == CourseStatus::Active)) {
        timers::set(tx, &Timer::Activity(id), tx.now + PAUSE)?;
    }
    Ok(())
}

fn start(tx: &mut Tx, thread: &Thread, mut now: Activity, kind: ActivityKind) -> Result<()> {
    let said = match (kind, &now.goal, &now.r#loop) {
        (ActivityKind::Goal, Some(goal), _) => format!("/goal {}", goal.objective),
        (ActivityKind::Loop, _, Some(it)) => typed(it),
        _ => return Ok(()),
    };
    let iteration = now.course(kind).map_or(1, |course| course.iterations + 1);
    let attachments = tx.document::<Vec<Attachment>>(&files(kind, thread.id))?;
    let turn = match turns::go_on_alone(tx, thread, ActivityTurn { kind, iteration }, said, attachments) {
        Ok(turn) => turn,
        // Its agent is not there any more, or cannot run.
        Err(error) => {
            hold(&mut now, Some(&error.problem().message));
            return save(tx, thread.id, now).map(drop);
        }
    };
    keep(tx, kind, thread.id, &[])?;
    if let Some(course) = now.course(kind) {
        course.iterations = iteration;
    }
    if let Some(it) = now.r#loop.as_mut().filter(|_| kind == ActivityKind::Loop) {
        settle(it, IterationStatus::Stopped, String::new(), tx.now);
        it.next_run_at = None;
        let (status, summary) = (IterationStatus::Running, String::new());
        it.history.push(Iteration {
            iteration,
            turn_id: turn.id,
            status,
            summary,
            started_at: tx.now,
            finished_at: None,
        });
        it.history.drain(..it.history.len().saturating_sub(KEPT));
    }
    save(tx, thread.id, now).map(drop)
}

/// The last run of a loop is over, if it was not.
fn settle(it: &mut Loop, status: IterationStatus, summary: String, now: Time) {
    if let Some(run) = it.history.last_mut().filter(|run| run.status == IterationStatus::Running) {
        (run.status, run.summary, run.finished_at) = (status, summary, Some(now));
    }
}

/// Pauses what is active.
fn hold(now: &mut Activity, why: Option<&str>) {
    for kind in KINDS {
        if let Some(course) = now.course(kind).filter(|course| course.status == CourseStatus::Active) {
            (course.status, course.error) = (CourseStatus::Paused, why.map(Into::into));
        }
    }
    if let Some(it) = now.r#loop.as_mut() {
        it.next_run_at = None;
    }
}

/// Takes over what a conversation was up to in the core before this one. It goes on when a person says so.
pub fn take_over(tx: &mut Tx, id: ThreadId, mut there: Activity, why: &str) -> Result<()> {
    hold(&mut there, Some(why));
    if let Some(it) = &mut there.r#loop {
        settle(it, IterationStatus::Stopped, String::new(), tx.now);
    }
    save(tx, id, there).map(drop)
}

/// The conversation is put away.
pub fn pause(tx: &mut Tx, id: ThreadId) -> Result<()> {
    pause_for(tx, id, None)
}

/// A person gave up what it would have gone on with.
pub fn stopped(tx: &mut Tx, id: ThreadId) -> Result<()> {
    pause_for(tx, id, Some(STOPPED))
}

fn pause_for(tx: &mut Tx, id: ThreadId, why: Option<&str>) -> Result<()> {
    let (mut now, busy) = (activity(tx, id)?, threads::is_busy(tx, id)?);
    hold(&mut now, why);
    if let Some(it) = now.r#loop.as_mut().filter(|_| !busy) {
        settle(it, IterationStatus::Stopped, String::new(), tx.now);
    }
    save(tx, id, now).map(drop)
}

/// A core starts: they go on as prompts do, unless somebody closed the last one or it was long ago.
pub fn recover(tx: &mut Tx, closed: bool, old: Time) -> Result<()> {
    let going = "SELECT id FROM threads WHERE data ->> 'activityControls' LIKE '%\"active\"%'";
    for id in tx.all(going, [], |row| row.get::<_, ThreadId>(0))? {
        let recent = "SELECT 1 FROM runs WHERE id = ?1 AND data ->> 'seen' > ?2
                      UNION ALL SELECT 1 FROM turns WHERE thread = ?1 AND queued > ?2 LIMIT 1";
        // A loop whose moment has not come yet has missed nothing.
        let waits = activity(tx, id)?.r#loop.and_then(|it| it.next_run_at).is_some_and(|at| at > old);
        if closed || !(waits || tx.one::<i64>(recent, (id, old))?.is_some()) {
            pause_for(tx, id, Some(RESTARTED))?;
        }
        look(tx, id)?;
    }
    Ok(())
}

/// A person asks for something else: what is done has been seen, and a goal that waited for an answer goes on after it.
pub fn prompted(tx: &mut Tx, id: ThreadId, said: &str) -> Result<()> {
    let mut now = activity(tx, id)?;
    now.tasks_dismissed |= !now.tasks.is_empty() && are_done(&now.tasks);
    if let Some(goal) = &mut now.goal {
        goal.dismissed |= goal.course.status == CourseStatus::Complete;
        if goal.blocked && !is_command(said) {
            goal.blocked = false;
            (goal.course.status, goal.course.error) = (CourseStatus::Active, None);
            tx.put_document(&since(id), &goal.course.iterations)?;
        }
    }
    save(tx, id, now).map(drop)
}

/// A turn is over, and its conversation is free.
pub fn ended(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let id = turn.thread_id;
    let mut now = activity(tx, id)?;
    if now.goal.is_none() && now.r#loop.is_none() {
        return Ok(());
    }
    let own = messages::activity_of(tx, turn.id)?;
    // One of a goal or a loop that was replaced or removed meanwhile says nothing of the present one.
    let counts = own.filter(|own| now.course(own.kind).is_some_and(|course| course.iterations == own.iteration));
    let texts = counts.map_or(Ok(vec![]), |_| messages::texts(tx, turn.id))?;
    let goes_on = tx.get::<Thread>(id)?.retry.is_some();
    match (counts.map(|own| own.kind), &mut now) {
        (Some(ActivityKind::Loop), Activity { r#loop: Some(it), .. }) => ran(it, turn, &texts, goes_on, tx.now),
        (Some(ActivityKind::Goal), Activity { goal: Some(goal), .. })
            if turn.status == TurnStatus::Done && goal.course.status == CourseStatus::Active =>
        {
            judge(tx, id, goal, &texts)?;
        }
        _ => {}
    }
    let upkeep = matches!(turn.execution.operation, Some(Operation::Compact | Operation::Background));
    if turn.status != TurnStatus::Done && !goes_on && !upkeep && own.is_some() == counts.is_some() {
        hold(&mut now, Some(turn.error.as_deref().unwrap_or(STOPPED)));
    }
    save(tx, id, now)?;
    look(tx, id)
}

fn ran(it: &mut Loop, turn: &Turn, texts: &[String], goes_on: bool, now: Time) {
    let status = match turn.status {
        TurnStatus::Done => IterationStatus::Done,
        TurnStatus::Stopped => IterationStatus::Stopped,
        TurnStatus::Error | TurnStatus::Queued | TurnStatus::Running => IterationStatus::Error,
    };
    if !goes_on {
        let said = summary(texts);
        let summary = if said.is_empty() { turn.error.clone().unwrap_or_default() } else { said };
        settle(it, status, summary, now);
    }
    if status == IterationStatus::Done && is_over(it) {
        (it.course.status, it.next_run_at) = (CourseStatus::Complete, None);
    } else if it.course.status == CourseStatus::Active {
        it.next_run_at = Some(now + Duration::from_millis(it.interval_ms));
    }
}

/// Whether an agent that worked on a goal says that it is there, or cannot go on.
fn judge(tx: &mut Tx, id: ThreadId, goal: &mut Goal, texts: &[String]) -> Result<()> {
    let claims = |what: &str| texts.iter().any(|text| last_line(text) == Some(what));
    goal.blocked = claims(BLOCKED);
    let silent = goal.course.iterations.saturating_sub(tx.document(&since(id))?);
    let (status, error) = if goal.blocked {
        (CourseStatus::Paused, Some("The agent reported a blocker. Reply to resume.".into()))
    } else if claims(REACHED) {
        (CourseStatus::Complete, None)
    } else if silent >= SILENT {
        let why = format!("Paused after {SILENT} turns without a completion claim. Resume to continue.");
        (CourseStatus::Paused, Some(why))
    } else {
        return Ok(());
    };
    (goal.course.status, goal.course.error) = (status, error);
    Ok(())
}

/// A rewind takes back the turns that are now of the conversation `gone`. Gives what was there before and after.
pub fn cut(tx: &mut Tx, id: ThreadId, gone: ThreadId) -> Result<[Activity; 2]> {
    let before = activity(tx, id)?;
    let mut after = before.clone();
    for kind in KINDS {
        let Some(first) = first(tx, gone, kind)? else { continue };
        if let Some(course) = after.course(kind).filter(|course| course.iterations >= first) {
            course.iterations = first - 1;
            if course.status == CourseStatus::Complete {
                course.status = CourseStatus::Paused;
            }
        }
        if let Some(it) = after.r#loop.as_mut().filter(|_| kind == ActivityKind::Loop) {
            it.history.retain(|run| run.iteration < first);
        }
    }
    Ok([before, save(tx, id, after)?])
}

/// The first iteration that a conversation holds.
fn first(db: &Db, thread: ThreadId, kind: ActivityKind) -> Result<Option<u32>> {
    let sql = "SELECT min(head ->> '$.activity.iteration') FROM parts JOIN messages ON message = messages.seq
               WHERE thread = ?1 AND head ->> '$.activity.kind' = ?2";
    let kind = match kind {
        ActivityKind::Goal => "goal",
        ActivityKind::Loop => "loop",
    };
    Ok(db.one::<Option<u32>>(sql, (thread, kind))?.flatten())
}

/// The turns are back. What a person changed since stays.
pub fn give_back(tx: &mut Tx, id: ThreadId, [before, after]: [Activity; 2]) -> Result<()> {
    let mut now = activity(tx, id)?;
    if now.goal == after.goal {
        now.goal = before.goal;
    }
    if now.r#loop == after.r#loop {
        now.r#loop = before.r#loop;
    }
    save(tx, id, now).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doing(goal: Option<u32>, run: Option<i64>) -> Activity {
        let goal = goal.map(|iterations| Goal {
            objective: "win".into(),
            course: Course { iterations, ..begun() },
            dismissed: false,
            blocked: false,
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
            (doing(Some(3), None), true, true, Next::Nothing),
            (doing(Some(0), None), true, true, Next::Turn(ActivityKind::Goal)),
            (doing(Some(3), Some(5)), true, true, run),
            (doing(Some(3), Some(50)), true, false, Next::Turn(ActivityKind::Goal)),
            (doing(Some(3), Some(50)), true, true, Next::At(Time(50))),
        ];
        for (activity, free, waits, expected) in cases {
            assert_eq!(next(&activity, Time(10), free, waits), expected, "{activity:?} {free} {waits}");
        }
    }
}
