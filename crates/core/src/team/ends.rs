//! How a child ends, and how its parent hears of it: once, whatever happens to the core in between.

use super::{Given, Left, Parent, awaits_its_work, is_held, post, view};
use crate::{
    App, asks, background, council,
    error::{Result, log},
    letters, mochis,
    store::{Document, Tx},
    timers::{self, Timer},
    turns, words, workflows, worktrees,
};
use api::{
    ThreadId, TurnId,
    letters::{LetterStatus, Origin},
    threads::{BackgroundEnd, BackgroundRecord, BackgroundState, BackgroundWait, Interruption, Thread, ThreadStatus},
    turns::{Operation, Turn, TurnStatus},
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
    /// The core tries it again.
    Again,
    /// What it left running will wake it.
    Checkpoint,
    Final,
}

fn how(operation: Option<Operation>, status: TurnStatus, again: bool, leaves: bool) -> How {
    match operation {
        Some(Operation::Compact) => How::Aside,
        _ if again => How::Again,
        _ if leaves && status == TurnStatus::Done => How::Checkpoint,
        _ => How::Final,
    }
}

/// A turn is over, or what was planned after it is given up.
pub fn ended(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let thread = tx.get::<Thread>(turn.thread_id)?;
    let Some(parent) = Parent::of(tx, &thread)? else { return Ok(()) };
    let mut left: Vec<_> = background::running(tx, thread.id)?.iter().map(name).collect();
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
    match how(turn.execution.operation, turn.status, thread.retry.is_some(), !left.is_empty()) {
        How::Aside | How::Again => {}
        How::Checkpoint => {
            let wait = BackgroundWait::Waiting { r#for: left.join(", "), since: tx.now, until: None };
            let thread = tx.edit(thread.id, |thread: &mut Thread| thread.background_wait = Some(wait))?;
            tell(tx, turn, &thread)?;
        }
        How::Final => {
            asks::close_all(tx, thread.id)?;
            // Its worktree is looked at first, and the parent told what became of it.
            if Given::of(tx, thread.id)?.apart && thread.worktree_removed.is_none() {
                let now = tx.now;
                timers::set(tx, &Timer::Result(turn.id), now)?;
            } else {
                tell(tx, turn, &thread)?;
            }
        }
    }
    parent.hears(tx, thread.id)
}

fn name(record: &BackgroundRecord) -> String {
    record.task.description.trim().into()
}

/// Looks at the worktree of a child whose turn is over, then tells its parent. The timer stays set until that is done.
pub fn settle(tx: &mut Tx, turn: TurnId) -> Result<()> {
    if tx.find::<Turn>(turn)?.is_some() {
        let later = tx.now + LOOK;
        timers::set(tx, &Timer::Result(turn), later)?;
        tx.then(move |app| {
            tokio::spawn(async move {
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
    let left = worktrees::leave(app, &thread).await;
    app.write(|tx| {
        timers::unset(tx, &Timer::Result(turn))?;
        let Some(turn) = tx.find::<Turn>(turn)? else { return Ok(()) };
        let Some(thread) = tx.find::<Thread>(thread.id)? else { return Ok(()) };
        let left = left.unwrap_or_else(|error| Left { error: Some(error.problem().message), ..Left::default() });
        let given = Given { left: Some(left), ..Given::of(tx, thread.id)? };
        given.put(tx, thread.id)?;
        tell(tx, &turn, &thread)
    })
}

/// The last core left before some parents heard: they do now.
pub fn recover(app: &'static App) -> Result<()> {
    app.write(|tx| tx.execute("UPDATE timers SET at = 0 WHERE what LIKE '{\"Result\"%'", []).map(drop))
}

/// Writes to the parent of a child how a turn of it ended.
fn tell(tx: &mut Tx, turn: &Turn, child: &Thread) -> Result<()> {
    let Some(parent) = Parent::of(tx, child)? else { return Ok(()) };
    let given = Given::of(tx, child.id)?;
    let folder = view::folder(child, &given);
    let Given { step, council, pass, .. } = given;
    if pass {
        return mochis::pass_ended(tx, turn);
    }
    if let Some(council) = council {
        return council::ended(tx, council, turn, child);
    }
    if let Some(step) = step
        && workflows::ended(tx, &step, turn, child, folder.clone())?
    {
        return Ok(());
    }
    // Whoever stopped all of it knows.
    let knows = match &parent {
        Parent::Here(parent) => parent.archived || is_held(tx, parent)?,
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
            let status = serde_json::to_value(turn.status)?;
            let head = format!("{title}: {}", status.as_str().unwrap_or_default());
            (head, folder.map(|folder| format!("\n{}", folder.line())).unwrap_or_default())
        }
    };
    let room = LONGEST.saturating_sub(head.chars().count() + tail.chars().count() + 1);
    let answer = view::start(&view::answer(tx, turn)?, turn, room);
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
/// waking its parent is its result, and is told as one.
pub fn say_aloud(tx: &mut Tx, child: &Thread) -> Result<()> {
    if child.status != ThreadStatus::Idle || !child.pull_request_watches.is_empty() {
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

/// Something that a child had left running is over, and this still runs. If that was to wake it, somebody has to see that
/// it does.
pub fn work_ended(
    tx: &mut Tx,
    id: ThreadId,
    gone: &[BackgroundRecord],
    why: Option<BackgroundEnd>,
    left: &[BackgroundRecord],
) -> Result<()> {
    let child = tx.get::<Thread>(id)?;
    let Some(BackgroundWait::Waiting { r#for, since, .. }) = &child.background_wait else { return Ok(()) };
    let reason = match why {
        Some(BackgroundEnd::ProviderReported | BackgroundEnd::NoLongerReported) => {
            let at = tx.now + turns::GRACE;
            if left.is_empty() && Parent::of(tx, &child)?.is_some() {
                let wait = BackgroundWait::Waiting { r#for: r#for.clone(), since: *since, until: Some(at) };
                tx.edit(id, |thread: &mut Thread| thread.background_wait = Some(wait))?;
            }
            return timers::set(tx, &Timer::Woken(id), at);
        }
        None => Interruption::Cancelled,
        Some(BackgroundEnd::SessionEnded) => Interruption::SessionEnded,
        Some(BackgroundEnd::CoreRestarted) => Interruption::CoreRestarted,
    };
    // Whoever cancelled it knows.
    interrupted(tx, &child, &list(gone), reason, reason != Interruption::Cancelled)
}

fn list(records: &[BackgroundRecord]) -> String {
    let mut names: Vec<_> = records.iter().map(name).collect();
    names.dedup();
    names.join(", ")
}

/// What a child waited for will not wake it: its last answer is all it says, until somebody tells it more.
fn interrupted(tx: &mut Tx, child: &Thread, names: &str, reason: Interruption, tells: bool) -> Result<()> {
    let id = child.id;
    let Some(parent) = Parent::of(tx, child)? else { return Ok(()) };
    let (names, words) = (names.to_string(), reason.words());
    let wait = BackgroundWait::Interrupted { r#for: names.clone(), reason, at: tx.now };
    let child = tx.edit(id, |thread: &mut Thread| thread.background_wait = Some(wait))?;
    let Some(turn) = turns::last(tx, id)? else { return Ok(()) };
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

/// What a child left running ended a while ago, and it still has not said more. It is asked for its result, unless
/// what it waited for failed.
pub fn ask_final(tx: &mut Tx, id: ThreadId) -> Result<()> {
    let Some(child) = tx.find::<Thread>(id)? else { return Ok(()) };
    let Some(BackgroundWait::Waiting { r#for: names, .. }) = &child.background_wait else { return Ok(()) };
    let is_at_it = child.background_work.is_some() || child.wake.is_some();
    // It is asked once whoever paused its team or its run lets it go on.
    if is_at_it || child.archived || is_held(tx, &child)? || workflows::is_paused(tx, id)? {
        return Ok(());
    }
    let since = turns::last(tx, id)?.and_then(|turn| turn.finished_at);
    let mut failed = background::ended(tx, id)?;
    failed.retain(|record| record.finished_at >= since && record.state != BackgroundState::Completed);
    if let Some(first) = failed.first() {
        let reason = match (first.reason, first.state) {
            (Some(BackgroundEnd::NoLongerReported), _) => Interruption::NoLongerReported,
            (Some(BackgroundEnd::SessionEnded), _) => Interruption::SessionEnded,
            (Some(BackgroundEnd::CoreRestarted), _) => Interruption::CoreRestarted,
            (_, BackgroundState::Cancelled) => Interruption::Cancelled,
            _ => Interruption::Error,
        };
        return interrupted(tx, &child, &list(&failed), reason, true);
    }
    let text = format!(
        "Your background work ({names}) completed, but no turn of yours followed it, so your last answer is still a \
         checkpoint. Check how that work ended and give your final result now."
    );
    turns::go_on(tx, id, Operation::Background, text, "Background work completed: final result asked")
}

#[cfg(test)]
mod tests {
    use super::{How, how};
    use api::turns::{
        Operation::{Background, Compact, Delegation},
        TurnStatus::{Done, Error, Stopped},
    };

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
