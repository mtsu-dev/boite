//! How a child ends, and how its parent hears of it: once, whatever happens to the core in between.

use super::{Given, Left, Parent, awaits_its_work, changed, is_child, is_held, long, may_wake, paused, post, view};
use crate::{
    App, asks, background, contacts, council, drafts,
    error::{Result, log},
    group, letters, mochis,
    store::{Document, Tx},
    timers::{self, Timer},
    turns, words, workflows, worktrees,
};
use api::{
    ThreadId, Time, TurnId,
    letters::{LetterStatus, Origin},
    team::{FolderState, OwnFolder, PauseOrigin},
    threads::{BackgroundEnd, BackgroundRecord, BackgroundWait, Interruption, Thread, ThreadStatus},
    turns::{Execution, Operation, Turn, TurnStatus},
};
use std::time::Duration;

/// The longest letter, in characters.
pub const LONGEST: usize = 4000;
/// How long looking at a worktree may take, before the next core or this one looks again.
const LOOK: Duration = Duration::from_secs(60);

/// What the end of a turn is, for the parent of the child it was in.
#[derive(Debug, PartialEq, Eq)]
enum How {
    /// It was not about the task.
    Aside,
    /// The core tries it again, or a message that it gave way to has it go on.
    Again,
    /// What it left running will wake it.
    Checkpoint,
    Final,
}

fn how(operation: Option<Operation>, status: TurnStatus, again: bool, leaves: bool) -> How {
    match operation {
        Some(Operation::Compact | Operation::Keepalive) => How::Aside,
        _ if again => How::Again,
        _ if leaves && status == TurnStatus::Done => How::Checkpoint,
        _ => How::Final,
    }
}

/// A turn is over, or what was planned after it is given up.
pub fn ended(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let thread = tx.get::<Thread>(turn.thread_id)?;
    let Some(parent) = Parent::of(tx, &thread)? else { return Ok(()) };
    long::outdated(tx, thread.id, Some(turn.id))?;
    // It gave way to a message of a person, and what comes of that is the result.
    let Execution { queued_input_session: told, queued_input_interrupted: failed, .. } = &turn.execution;
    if (told.is_some() || *failed == Some(true)) && !turns::is_free(tx, thread.id)? {
        return parent.hears(tx, thread.id);
    }
    let running = background::running(tx, thread.id)?;
    let mut left: Vec<_> = (!running.is_empty()).then(|| background::names(&running)).into_iter().collect();
    if let Some(wake) = &thread.wake {
        left.push(wake.reason.clone().unwrap_or_else(|| "a scheduled wake".into()));
    }
    // A pass, a step or a member that gave its answer needs nothing more, and its run or its council waits for it.
    if !left.is_empty()
        && match Given::of(tx, thread.id)? {
            Given { step: Some(step), .. } => workflows::has_answered(tx, &step, turn)?,
            Given { pass: true, .. } => true,
            Given { council, .. } => council.is_some() && council::has_answered(tx, turn)?,
        }
    {
        turns::stop_all(tx, thread.id)?;
        left.clear();
    }
    // What was written may still wait for its person to let it go.
    let is_followed = gave_way(turn) && (drafts::waits(tx, thread.id)? || !turns::is_free(tx, thread.id)?);
    let again = thread.retry.is_some() || is_followed;
    match how(turn.execution.operation, turn.status, again, !left.is_empty()) {
        // Upkeep says nothing of the task. What the child waits for may have ended under it, when nobody looks at that.
        How::Aside if left.is_empty() && awaits_its_work(&thread) => background::rested(tx, thread.id, false)?,
        How::Aside => {}
        // It has nothing to say soon, if its plan is used up: what the others said waits for it no more.
        How::Again => parent.reads(tx)?,
        How::Checkpoint => {
            let wait = BackgroundWait::Waiting { r#for: left.join(", "), since: tx.now, until: None };
            let thread = tx.edit(thread.id, |thread: &mut Thread| thread.background_wait = Some(wait))?;
            tell(tx, turn, &thread)?;
            // Its next turn began before this was told, and says at its own end what is left to wait for.
            if turns::running(tx, thread.id)?.is_some_and(|next| !turns::is_upkeep(&next)) {
                tx.edit(thread.id, |thread: &mut Thread| thread.background_wait = None)?;
            }
        }
        How::Final => {
            // Nothing is left to wait for, whatever an earlier turn had left.
            let thread = if awaits_its_work(&thread) {
                tx.edit(thread.id, |thread: &mut Thread| thread.background_wait = None)?
            } else {
                thread
            };
            asks::close_questions(tx, thread.id)?;
            // Its worktree is looked at first, and the parent told what became of it.
            if Given::of(tx, thread.id)?.apart && thread.worktree_removed.is_none() {
                let now = tx.now;
                timers::set(tx, &Timer::Result(turn.id), now)?;
            } else {
                tell(tx, turn, &thread)?;
            }
        }
    }
    parent.hears(tx, turn.thread_id)
}

/// Whether a turn stopped for what a person wrote to a child.
fn gave_way(turn: &Turn) -> bool {
    turn.execution.queued_input_session.is_some() || turn.execution.queued_input_interrupted == Some(true)
}

/// Whether a child said what came of its task, with nothing left to wait for. What a person makes then of a setting that
/// it asked for is no more work for it, nor news for its parent.
pub fn has_ended(tx: &Tx, id: ThreadId) -> Result<bool> {
    let child = tx.get::<Thread>(id)?;
    let goes_on = child.retry.is_some() || child.background_wait.is_some() || may_wake(&child);
    if goes_on || !is_child(tx, &child)? || !turns::active(tx, id)?.iter().all(turns::is_upkeep) {
        return Ok(false);
    }
    Ok(match turns::last_work(tx, id)? {
        Some(last) => !(gave_way(&last) && drafts::waits(tx, id)?),
        None => false,
    })
}

/// A person took back all that waited for a child. If it gave way to that, how it ended is its result after all.
pub fn unfollowed(tx: &mut Tx, id: ThreadId) -> Result<()> {
    match turns::last_work(tx, id)?.filter(gave_way) {
        Some(turn) if turns::is_free(tx, id)? => ended(tx, &turn),
        _ => Ok(()),
    }
}

/// Looks at the worktree of a child whose turn is over, then tells its parent. The timer stays set until that is done.
pub fn settle(tx: &mut Tx, turn: TurnId) -> Result<()> {
    if tx.find::<Turn>(turn)?.is_some() {
        let later = tx.now + LOOK;
        timers::set(tx, &Timer::Result(turn), later)?;
        tx.then(move |app| {
            host::task::spawn(async move {
                if let Err(error) = look(app, turn).await {
                    log!("result of {turn}: {error:?}");
                }
            });
        });
    }
    Ok(())
}

async fn look(app: &'static App, turn: TurnId) -> Result<()> {
    let thread = app.read(|view| view.get::<Thread>(view.get::<Turn>(turn)?.thread_id))?;
    if app.read(|view| Given::of(view, thread.id))?.job {
        contacts::work_ended(app, turn).await?;
        return app.write(|tx| timers::unset(tx, &Timer::Result(turn)));
    }
    let left = worktrees::leave(app, &thread).await;
    app.write(|tx| {
        timers::unset(tx, &Timer::Result(turn))?;
        let Some(turn) = tx.find::<Turn>(turn)? else { return Ok(()) };
        let Some(thread) = tx.find::<Thread>(thread.id)? else { return Ok(()) };
        let left = left.unwrap_or_else(|error| Left { error: Some(error.problem().message), ..Left::default() });
        let given = Given { left: Some(left), ..Given::of(tx, thread.id)? };
        given.put(tx, thread.id)?;
        tell(tx, &turn, &thread)?;
        // Whoever waits for it waits to hear what became of the worktree too, also where nothing is told.
        Parent::of(tx, &thread)?.map_or(Ok(()), |parent| parent.sees(tx, thread.id))
    })
}

/// Those that wait for what they left running, in the words of `threads_waiting`.
const WAITING: &str = "SELECT id FROM threads INDEXED BY threads_waiting
    WHERE NOT archived AND data ->> '$.backgroundWait.state' = 'waiting'";

/// The last core left before some parents heard: they do now.
pub fn recover(app: &'static App) -> Result<()> {
    app.write(|tx| {
        tx.execute("UPDATE timers SET at = 0 WHERE what LIKE '{\"Result\"%'", [])?;
        tx.all(WAITING, [], |row| row.get(0))?.into_iter().try_for_each(|child| waits_still(tx, child))
    })
}

/// A child that waits as the core starts may do so for work that is over, whatever the last core missed of that end. It
/// is asked for its result then, unless it has given one since.
fn waits_still(tx: &mut Tx, id: ThreadId) -> Result<()> {
    let child = tx.get::<Thread>(id)?;
    let Some(BackgroundWait::Waiting { since, .. }) = child.background_wait else { return Ok(()) };
    if turns::has_running(tx, id)? || timers::is_set(tx, &Timer::Woken(id))? {
        return Ok(());
    }
    if turns::last_work(tx, id)?.is_none_or(|last| last.status != TurnStatus::Done || last.started_at >= Some(since)) {
        tx.edit(id, |thread: &mut Thread| thread.background_wait = None)?;
        changed(tx, id);
        return Ok(());
    }
    let is_gone = tx.find::<turns::Run>(id)?.is_none();
    background::rested(tx, id, is_gone)
}

/// Writes to the parent of a child how a turn of it ended.
fn tell(tx: &mut Tx, turn: &Turn, child: &Thread) -> Result<()> {
    let Some(parent) = Parent::of(tx, child)? else { return Ok(()) };
    let given = Given::of(tx, child.id)?;
    if given.job {
        return Ok(());
    }
    let folder = view::folder(child, &given);
    let Given { step, council, pass, .. } = given;
    if pass {
        return mochis::pass_ended(tx, turn);
    }
    if let Some(council) = council {
        return council::ended(tx, council, turn, child);
    }
    // Its parent had it go on before this was looked at: what it says then is the end.
    if turns::is_taken_up(tx, turn.id)? {
        return Ok(());
    }
    if let Some(step) = step
        && workflows::ended(tx, &step, turn, child, folder.clone())?
    {
        return Ok(());
    }
    // Whoever stopped all of it knows, or put it away. Where a core was closed instead, no parent does.
    let knows = match &parent {
        Parent::Here(parent) => {
            let is_cut = matches!(paused(tx, parent.id)?, Some((PauseOrigin::Restart, _)));
            parent.archived || child.archived || !is_cut && is_held(tx, parent)?
        }
        Parent::Elsewhere(guest) => guest.silent.is_some_and(|at| turn.queued_at <= at),
    };
    if turn.status == TurnStatus::Stopped && knows {
        return Ok(());
    }
    let title = &child.title;
    let waiting = match &child.background_wait {
        Some(BackgroundWait::Waiting { r#for, .. }) => Some(words::start(r#for, 600)),
        _ => None,
    };
    let (head, tail) = match waiting {
        Some(names) => (
            format!(
                "{title}: waiting on its background work ({names})\nCheckpoint, not its final result: that work wakes it \
                 and its final result follows."
            ),
            String::new(),
        ),
        None => {
            let status = api::to_value(&turn.status)?;
            let head = format!("{title}: {}", status.as_str().unwrap_or_default());
            let tail = |folder: OwnFolder| match &parent {
                Parent::Elsewhere(_) if folder.state == FolderState::Kept => {
                    format!("\n{} It is on {}, where the branch stays.", folder.line(), group::own_name())
                }
                _ => format!("\n{}", folder.line()),
            };
            (head, folder.map(tail).unwrap_or_default())
        }
    };
    let room = LONGEST.saturating_sub(head.chars().count() + tail.chars().count() + 1);
    let answer = view::start(tx, &view::answer(tx, turn)?, turn, room)?;
    let text = format!("{head}\n{answer}{tail}");
    let mut letter = parent.letter(tx, format!("result:{}", turn.id), Origin::Result, child, text)?;
    letter.checkpoint = awaits_its_work(child).then_some(true);
    if matches!(parent, Parent::Here(_)) && is_quiet(turn, child) {
        (letter.quiet, letter.status) = (Some(true), LetterStatus::Delivered);
    }
    post(tx, &letter)
}

/// Whether what a child says is for the conversation of its parent and not for the agent: it takes care of a pull
/// request, and this answers the news of that one or of its own work. What it writes by itself still wakes its parent.
fn is_quiet(turn: &Turn, child: &Thread) -> bool {
    let is_own = matches!(turn.execution.operation, Some(Operation::PullRequest | Operation::Background));
    is_own && turn.status == TurnStatus::Done && !child.pull_request_watches.is_empty()
}

/// The last pull request a child took care of is out of its hands, and nothing will wake it: what it said last without
/// waking its parent is its result, and is told as one. Not where somebody stopped it or put it away.
pub fn unwatched(tx: &mut Tx, id: ThreadId) -> Result<()> {
    let child = &tx.get::<Thread>(id)?;
    if child.archived || child.status != ThreadStatus::Idle || !child.pull_request_watches.is_empty() {
        return Ok(());
    }
    let last = "WHERE sender = ?1 AND id LIKE 'result:%' ORDER BY seq DESC LIMIT 1";
    let Some(last) = letters::all(tx, last, [child.id])?.pop().filter(|last| last.quiet == Some(true)) else {
        return Ok(());
    };
    let Some(parent) = Parent::of(tx, child)? else { return Ok(()) };
    let letter = parent.letter(tx, format!("{}:watch-ended", last.id), Origin::Result, child, last.text)?;
    post(tx, &letter)
}

/// Something that a child had left running went with its agent.
pub fn work_ended(tx: &mut Tx, id: ThreadId, gone: &[BackgroundRecord], why: BackgroundEnd, tells: bool) -> Result<()> {
    let child = tx.get::<Thread>(id)?;
    if !awaits_its_work(&child) {
        return Ok(());
    }
    let is_restart = why == BackgroundEnd::CoreRestarted;
    let reason = if is_restart { Interruption::CoreRestarted } else { Interruption::SessionEnded };
    interrupted(tx, &child, background::names(gone), reason, tells)
}

/// All that a child waited for is over: it has until then to go on by itself.
pub fn wakes_by(tx: &mut Tx, id: ThreadId, at: Time) -> Result<()> {
    let child = tx.get::<Thread>(id)?;
    if let Some(BackgroundWait::Waiting { r#for, since, .. }) = child.background_wait {
        let wait = BackgroundWait::Waiting { r#for, since, until: Some(at) };
        tx.edit(id, |thread: &mut Thread| thread.background_wait = Some(wait))?;
    }
    Ok(())
}

/// What a child waited for will not wake it: its last answer is all it says, until somebody tells it more.
fn interrupted(tx: &mut Tx, child: &Thread, names: String, reason: Interruption, tells: bool) -> Result<()> {
    let id = child.id;
    let Some(parent) = Parent::of(tx, child)? else { return Ok(()) };
    let words = reason.words();
    let wait = BackgroundWait::Interrupted { r#for: names.clone(), reason, at: tx.now };
    let child = tx.edit(id, |thread: &mut Thread| thread.background_wait = Some(wait))?;
    let Some(turn) = turns::last_work(tx, id)? else { return Ok(()) };
    let Given { step, council, .. } = Given::of(tx, id)?;
    if let Some(council) = council {
        return council::through(tx, council, id, Some("its background work ended without waking it".into()));
    }
    if let Some(step) = step {
        let why = format!(
            "It was waiting on its background work ({names}), which ended without waking it: {words}. Its last answer \
             was a checkpoint, not its result."
        );
        let why = tells.then_some(why);
        if workflows::lost(tx, &step, id, why)? {
            return Ok(());
        }
    }
    let resume = match parent {
        Parent::Here(_) => format!("boite delegate resume {id} continues it; "),
        Parent::Elsewhere(_) => String::new(),
    };
    let text = format!(
        "{}: interrupted\nIt was waiting on its background work ({names}), which ended without waking it: {words}. Its \
         last message was a checkpoint, not its final result. {resume}boite send {id} \"<instruction>\" steers it.",
        child.title
    );
    if tells {
        let letter = parent.letter(tx, format!("interrupted:{}", turn.id), Origin::Result, &child, text)?;
        post(tx, &letter)?;
    }
    parent.sees(tx, id)
}

/// What a child left running ended a while ago, and it still has not said more: it is asked for its result, unless there
/// will be none.
pub fn not_woken(tx: &mut Tx, child: &Thread, left: Option<(String, Interruption)>) -> Result<()> {
    let id = child.id;
    let Some(BackgroundWait::Waiting { r#for: names, .. }) = &child.background_wait else { return Ok(()) };
    // It is asked once whoever paused its team or its run lets it go on.
    if is_held(tx, child)? || workflows::is_paused(tx, id)? {
        return Ok(());
    }
    if let Some((names, reason)) = left {
        return interrupted(tx, child, names, reason, true);
    }
    let text = format!(
        "Your background work ({names}) completed, but no turn of yours followed it, so your last answer is still a \
         checkpoint. Check how that work ended and give your final result now."
    );
    turns::go_on(tx, id, Operation::Background, text, "Background work completed: final result asked")
}

#[cfg(test)]
mod tests {
    use super::{How, WAITING, how};
    use crate::store::Db;
    use api::turns::{
        Operation::{Background, Compact, Delegation},
        TurnStatus::{Done, Error, Stopped},
    };

    #[test]
    fn a_start_opens_no_conversation_to_find_those_that_wait() {
        let db = Db::empty();
        assert_eq!(db.plan(WAITING), "SCAN threads USING COVERING INDEX threads_waiting");
        assert!(!db.opens(WAITING, "threads"));
    }

    #[test]
    fn a_turn_ends_in_one_of_four_ways() {
        for (operation, status, again, leaves, expected) in [
            (None, Done, false, false, How::Final),
            (Some(Delegation), Done, false, true, How::Checkpoint),
            (Some(Background), Done, false, false, How::Final),
            (Some(Compact), Done, false, true, How::Aside),
            (None, Error, true, true, How::Again),
            // Whatever it left, one that failed or was stopped is not going on.
            (None, Error, false, true, How::Final),
            (None, Stopped, false, true, How::Final),
        ] {
            assert_eq!(how(operation, status, again, leaves), expected, "{operation:?} {status:?}");
        }
    }
}
