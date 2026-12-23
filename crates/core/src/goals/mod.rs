//! Goals and loops: turns a conversation starts by itself, until its agent has reached what was asked, or for as long as
//! a person wants them.
//!
//! What comes [next] is decided in one place, asked again after every turn, every change of a goal or a loop, the end of
//! what the agent left running, and when a [timer](Timer::Activity) says so.

mod control;
mod words;

pub use control::{control, controls, set, set_on};
pub use words::{task, told};

use crate::{
    attachments, background, council,
    error::Result,
    messages,
    mochis::{self, End},
    moves,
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
        Activity, ActivityKind, ActivityTurn, ControlActivity, Course, CourseStatus, Goal, Iteration, IterationStatus,
        Loop, SetActivity,
    },
    composer::Choice,
    messages::Attachment,
    threads::{BackgroundKind, Thread},
    turns::{Operation, Turn, TurnStatus},
};
use control::is_over;
use serde::Deserialize;
use std::time::Duration;
use words::{BLOCKED, REACHED, last_line, summary, typed, without_claims};

/// After a turn, the prompt a person has ready comes first.
const PAUSE: Duration = Duration::from_millis(250);
/// An agent that never says it is done would go on for ever.
const SILENT: u32 = 20;
/// How many turns of a loop are remembered.
const KEPT: usize = 50;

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

/// What the turns of a goal or a loop run on, if a person wrote it for something else than what its conversation is on.
fn written_for(kind: ActivityKind, thread: ThreadId) -> String {
    match kind {
        ActivityKind::Goal => format!("goal-choice/{thread}"),
        ActivityKind::Loop => format!("loop-choice/{thread}"),
    }
}

/// How far its goal was when it was last set going.
fn since(thread: ThreadId) -> String {
    format!("goal-since/{thread}")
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
    let waits = team::has_work(tx, id)?
        || council::has_round(tx, id)?
        || background::running(tx, id)?.iter().any(|record| others.contains(&record.task.kind));
    match next(&now, tx.now, free, waits) {
        Next::Turn(_) if mochis::holds(tx, id, mochis::Source::Goal)? => Ok(()),
        Next::Turn(kind) => start(tx, &thread, now, kind),
        Next::At(at) => timers::set(tx, &Timer::Activity(id), at),
        Next::Nothing => Ok(()),
    }
}

/// Whether a conversation goes on by itself, for a goal or a loop.
pub fn goes_on(db: &Db, id: ThreadId) -> Result<bool> {
    let mut now = activity(db, id)?;
    Ok(KINDS.into_iter().any(|kind| now.course(kind).is_some_and(|course| course.status == CourseStatus::Active)))
}

/// Has [`due`] ask in a moment.
pub fn look(tx: &mut Tx, id: ThreadId) -> Result<()> {
    if goes_on(tx, id)? {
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
    let choice = tx.document::<Option<Choice>>(&written_for(kind, thread.id))?;
    let turn = match turns::go_on_alone(tx, thread, ActivityTurn { kind, iteration }, said, attachments, choice) {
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

/// The files that go with the first turn of each.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Files {
    pub goal: Vec<Attachment>,
    pub r#loop: Vec<Attachment>,
}

/// What each was written for.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Choices {
    goal: Option<Choice>,
    r#loop: Option<Choice>,
}

/// Takes over what a conversation was up to in the core before this one. If there is a reason `why` it waits, it goes on
/// when a person says so.
pub fn take_over(
    tx: &mut Tx,
    id: ThreadId,
    mut there: Activity,
    with: &Files,
    on: &Choices,
    why: Option<&str>,
) -> Result<()> {
    for (kind, files, choice) in
        [(ActivityKind::Goal, &with.goal, &on.goal), (ActivityKind::Loop, &with.r#loop, &on.r#loop)]
    {
        if there.course(kind).is_some() {
            keep(tx, kind, id, files)?;
            tx.put_document(&written_for(kind, id), choice)?;
        }
    }
    if why.is_some() {
        hold(&mut there, why);
        if let Some(it) = &mut there.r#loop {
            settle(it, IterationStatus::Stopped, String::new(), tx.now);
        }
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
        let is_recent = tx.one::<i64>(recent, (id, old))?.is_some();
        go_on(tx, id, !closed && is_recent, closed, old)?;
    }
    Ok(())
}

/// What one conversation was up to goes on after a pause of the core if it `is_recent`, or else waits for a person.
pub fn go_on(tx: &mut Tx, id: ThreadId, is_recent: bool, closed: bool, old: Time) -> Result<()> {
    let mut now = activity(tx, id)?;
    if !KINDS.into_iter().any(|kind| now.course(kind).is_some_and(|course| course.status == CourseStatus::Active)) {
        return Ok(());
    }
    // A loop whose moment has not come yet has missed nothing.
    let waits = now.r#loop.and_then(|it| it.next_run_at).is_some_and(|at| at > old);
    if closed || !(waits || is_recent) {
        pause_for(tx, id, Some(RESTARTED))?;
    }
    look(tx, id)
}

/// A person asks for something else: what is done has been seen, and a goal that waited for an answer goes on after it.
pub fn prompted(tx: &mut Tx, id: ThreadId, said: &str) -> Result<()> {
    let mut now = activity(tx, id)?;
    now.tasks_dismissed |= !now.tasks.is_empty() && are_done(&now.tasks);
    if let Some(goal) = &mut now.goal {
        goal.dismissed |= goal.course.status == CourseStatus::Complete;
        if goal.blocked && !messages::is_command(said) {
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
    // One of a goal or a loop that was replaced, removed or completed meanwhile says nothing of the present one.
    let counts = own.filter(|own| {
        let is_it = |course: &mut Course| course.iterations == own.iteration && course.status != CourseStatus::Complete;
        now.course(own.kind).is_some_and(is_it)
    });
    let texts = counts.map_or(Ok(vec![]), |_| messages::texts(tx, turn.id))?;
    let goes_on = turns::was_accident(tx, &tx.get(id)?)?;
    let mut end = None;
    match (counts.map(|own| own.kind), &mut now) {
        (Some(ActivityKind::Loop), Activity { r#loop: Some(it), .. }) => ran(it, turn, &texts, goes_on, tx.now),
        (Some(ActivityKind::Goal), Activity { goal: Some(goal), .. })
            if turn.status == TurnStatus::Done && goal.course.status == CourseStatus::Active =>
        {
            end = judge(tx, id, goal, &texts)?;
        }
        _ => {}
    }
    let was_at_work = |now: &Activity| now.goal.as_ref().is_some_and(|goal| goal.course.status == CourseStatus::Active);
    let upkeep = turns::is_upkeep(turn) || turn.execution.operation == Some(Operation::Background);
    if turn.status != TurnStatus::Done && !goes_on && !upkeep && own.is_some() == counts.is_some() {
        end = end.or(was_at_work(&now).then_some(End::Stopped));
        hold(&mut now, Some(turn.error.as_deref().unwrap_or(STOPPED)));
    }
    save(tx, id, now)?;
    if let Some(end) = end {
        mochis::goal_over(tx, id, end, &without_claims(&texts))?;
    }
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
fn judge(tx: &mut Tx, id: ThreadId, goal: &mut Goal, texts: &[String]) -> Result<Option<End>> {
    let claims = |what: &str| texts.iter().any(|text| last_line(text) == Some(what));
    goal.blocked = claims(BLOCKED);
    let silent = goal.course.iterations.saturating_sub(tx.document(&since(id))?);
    let (status, error, end) = if goal.blocked {
        (CourseStatus::Paused, Some("The agent reported a blocker. Reply to resume.".into()), End::Blocked)
    } else if claims(REACHED) {
        (CourseStatus::Complete, None, End::Reached)
    } else if silent >= SILENT {
        let why = format!("Paused after {SILENT} turns without a completion claim. Resume to continue.");
        (CourseStatus::Paused, Some(why), End::Stopped)
    } else {
        return Ok(None);
    };
    (goal.course.status, goal.course.error) = (status, error);
    Ok(Some(end))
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
    use super::{
        control::{begun, new_loop},
        *,
    };
    use api::activity::NewLoop;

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
