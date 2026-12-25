//! Going on without being asked, once something cut the work of an agent: an error, the end of the core, a compaction
//! with no answer after it, or the end of something it had left running and that never woke it.

use super::{
    alone::add,
    is_free, last_work, pump,
    resume::{CARRY_ON, Trouble, note, plan},
    stop,
};
use crate::{
    App, background,
    error::{Error, Result, log},
    store::{Db, Document, Tx},
    talk, team,
    words::start,
    worktrees,
};
use api::{
    ThreadId,
    threads::{Interruption, Thread},
    turns::{Operation, Retry, RetryKind, Turn, TurnStatus},
};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// How long it waits, one time in a row after the other. Then it leaves it to a person.
pub const TRIES: [Duration; 2] = [Duration::from_secs(60), Duration::from_secs(300)];
/// The same when the core is back: what cut it is over.
const BACK: Duration = Duration::from_secs(3);
/// How much of an error its agent is told.
const QUOTE: usize = 600;

/// What cut it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Cause {
    Crash,
    /// The Boite before this one left for it.
    Restart,
    Error(String),
    Compaction,
    /// What it had left running, and what became of that.
    Work(String, Interruption),
}

impl Cause {
    /// What its agent is told, and what a person reads in its place.
    pub fn words(&self) -> (String, &'static str) {
        match self {
            Self::Crash => {
                let said = "Boite stopped unexpectedly and restarted. Verify interrupted commands and resume where you \
                            stopped.";
                (said.into(), "Resumed after a crash")
            }
            Self::Restart => {
                let said = "Boite restarted during the previous turn. Verify interrupted commands and resume where you \
                            stopped.";
                (said.into(), "Resumed after a restart")
            }
            Self::Error(error) => {
                let cut = if error.chars().count() > QUOTE { " [cut]" } else { "" };
                let error = start(error, QUOTE);
                let said = format!(
                    "Your previous turn ended on an error before it finished: {error}{cut}\n\nBoite resumed the thread \
                     by itself. {CARRY_ON}"
                );
                (said, "Resumed after an error")
            }
            Self::Compaction => {
                let said = format!("The context compacted before the previous turn answered. {CARRY_ON}");
                (said, "Resumed after a compaction")
            }
            Self::Work(names, why) => {
                let said = format!(
                    "Background work you started ({names}) ended without waking you: {}. Check its result and start \
                     again what did not finish. {CARRY_ON}",
                    why.words()
                );
                (said, "Resumed after background work was interrupted")
            }
        }
    }
}

/// Plans to go on after a turn that was cut, unless it was often enough in a row.
pub fn go_on_after(tx: &mut Tx, turn: &Turn, cause: Cause) -> Result<()> {
    let (id, thread) = (turn.thread_id, tx.get::<Thread>(turn.thread_id)?);
    let is_back = matches!(cause, Cause::Crash | Cause::Restart | Cause::Work(_, Interruption::CoreRestarted));
    let is_worth_it = match turn.execution.operation {
        Some(Operation::Compact | Operation::Keepalive) => false,
        // It failed over a letter that nobody waits for. Cut by the core, it did not, and no letter is sent twice.
        Some(Operation::Coordination) => is_back,
        _ => true,
    };
    let Trouble { cut, review, .. } = Trouble::of(tx, id)?;
    // Whoever started a subagent hears how it failed, and says what is next.
    let is_theirs = !matches!(cause, Cause::Crash | Cause::Restart) && team::is_child(tx, &thread)?;
    if thread.archived || is_theirs || review == Some(turn.id) || !is_worth_it {
        return Ok(());
    }
    let wait = match cause {
        Cause::Restart => Some(Duration::ZERO),
        _ if is_back => Some(BACK),
        _ => None,
    };
    let Some(delay) = TRIES.get(cut).map(|delay| wait.unwrap_or(*delay)) else {
        note(tx, id, |trouble| (trouble.cut, trouble.cause) = (0, None))?;
        return tx
            .edit(id, |thread: &mut Thread| {
                if let Some(recovery) = &mut thread.recovery {
                    recovery.detail = Some("automatic recovery attempts ran out".into());
                }
            })
            .map(drop);
    };
    note(tx, id, |trouble| (trouble.cut, trouble.cause) = (cut + 1, Some(cause)))?;
    let (kind, at) = (RetryKind::AutoContinue, tx.now + delay);
    plan(tx, turn, Retry { kind, turn_id: turn.id, at, attempt: cut + 1, attempts: TRIES.len(), resets_at: None })
}

/// Whether a conversation goes on by itself with its goal. An error of its agent is one that a person has to see: what
/// was asked last is tried again, and the goal waits.
pub fn was_accident(db: &Db, thread: &Thread) -> Result<bool> {
    Ok(thread.retry.is_some() && !is_after_error(db, thread)?)
}

/// Whether what an error of its agent cut is about to go on.
pub fn is_after_error(db: &Db, thread: &Thread) -> Result<bool> {
    let is_planned = thread.retry.as_ref().is_some_and(|retry| retry.kind == RetryKind::AutoContinue);
    Ok(is_planned && matches!(Trouble::of(db, thread.id)?.cause, Some(Cause::Error(_))))
}

/// What an agent had left running ended a while ago, and it has not gone on by itself.
pub fn not_woken(tx: &mut Tx, id: ThreadId) -> Result<()> {
    let Some(thread) = tx.find::<Thread>(id)? else { return Ok(()) };
    let Some(turn) = last_work(tx, id)? else { return Ok(()) };
    if thread.archived || thread.background_work.is_some() || thread.wake.is_some() || !is_free(tx, id)? {
        return Ok(());
    }
    let left = background::left_by(tx, &turn)?;
    if team::is_child(tx, &thread)? {
        return team::not_woken(tx, &thread, left);
    }
    left.map_or(Ok(()), |(names, why)| miss(tx, &thread, &turn, names, why))
}

/// The core before this one left, and what an agent at rest had running went with it.
pub fn work_lost(tx: &mut Tx, id: ThreadId, names: String) -> Result<()> {
    let (Some(turn), true) = (last_work(tx, id)?, is_free(tx, id)?) else { return Ok(()) };
    let thread = tx.get::<Thread>(id)?;
    if team::is_child(tx, &thread)? { Ok(()) } else { miss(tx, &thread, &turn, names, Interruption::CoreRestarted) }
}

fn miss(tx: &mut Tx, thread: &Thread, turn: &Turn, names: String, why: Interruption) -> Result<()> {
    if turn.status != TurnStatus::Done || thread.retry.is_some() {
        return Ok(());
    }
    go_on_after(tx, turn, Cause::Work(names, why))
}

/// An update of its agent ended what a conversation at rest had left running, and it goes on after that.
pub fn work_replaced(tx: &mut Tx, id: ThreadId) -> Result<()> {
    let thread = tx.get::<Thread>(id)?;
    if team::is_child(tx, &thread)? { team::go_on(tx, &thread) } else { review_loss(tx, id) }
}

/// The agent of a conversation at rest ended over what it had left running: another one looks at what is left of it. It
/// does so once until a person writes, for one that ends each time would never be done.
pub fn review_loss(tx: &mut Tx, id: ThreadId) -> Result<()> {
    let (Some(turn), true) = (last_work(tx, id)?, is_free(tx, id)?) else { return Ok(()) };
    let thread = tx.get::<Thread>(id)?;
    if thread.archived
        || thread.retry.is_some()
        || thread.recovery.is_some()
        || turn.status == TurnStatus::Stopped
        || Trouble::of(tx, id)?.review.is_some()
        || !background::owes_loss(tx, id)?
        || talk::is_held(tx, id)?
        || team::is_child(tx, &thread)?
    {
        return Ok(());
    }
    let text = "Review the unfinished background work Boite reports. Check its state, restart it where appropriate, or \
                report what did not finish.";
    let review = add(tx, id, Operation::Resume, text.into(), "Background work recovery")?;
    tx.edit(review.id, |turn: &mut Turn| turn.execution.background_recovery = Some(true))?;
    note(tx, id, |trouble| trouble.review = Some(review.id))?;
    pump(tx, id)
}

/// An agent fails in a folder that is gone, and would again: a person says first where it goes on.
pub async fn look_for_folder(app: &'static App, turn: Turn) {
    let thread = turn.thread_id;
    let Err(Error::Because(_, why)) = worktrees::ready(app, thread, Some(turn.id)).await else { return };
    if why["reason"] != "cwd-gone" {
        return;
    }
    let left = app.write(|tx| {
        if tx.get::<Thread>(thread)?.retry.is_some_and(|retry| retry.turn_id == turn.id) {
            stop::stay(tx, turn.id)?;
        }
        tx.edit(thread, |thread: &mut Thread| {
            if let Some(recovery) = thread.recovery.as_mut().filter(|recovery| recovery.turn_id == turn.id) {
                recovery.detail = Some("the working directory is unavailable".into());
            }
        })
    });
    if let Err(error) = left {
        log!("{thread}: {error:?}");
    }
}
