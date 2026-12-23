//! The question an agent is asked once all that its conversation linked is merged or closed: is it done?

use super::Pulls;
use crate::{
    error::Result,
    mochis,
    store::{Db, Document, Tx},
    team, threads,
    timers::{self, Timer},
    turns,
};
use api::{
    ThreadId,
    projects::Project,
    pulls::PullState,
    threads::Thread,
    turns::{Operation, Turn, TurnStatus},
};
use std::time::Duration;

/// Long enough for whoever merged to write something first.
const WAIT: Duration = Duration::from_secs(60);
/// An agent that ended longer ago has nothing fresh to go by.
const RECENT: Duration = Duration::from_secs(60 * 60);
const RULE: &str = "Run `boite thread done` now, unless the user still needs something new from this thread (a result \
                    they have not seen, a failure, a decision to make, a build or change to try, something asked or \
                    offered they have not answered) or its task has a part left beyond these pull requests (another \
                    step they asked for, a parallel PR). Nothing else keeps it open: not a recap of what they already \
                    read, main's CI, cleanup or an optional idea. The thread goes to Done once this turn ends and the \
                    user has read your answer; the user can restore it.";

/// `#1 merged, #2 closed`, once nothing is open and the agent was not asked yet.
fn summary(pulls: &Pulls) -> Option<String> {
    let is_open = pulls.links.iter().any(|link| link.state == PullState::Open);
    if is_open || pulls.links.iter().all(|link| pulls.asked.contains(&link.url)) {
        return None;
    }
    let ends = pulls
        .links
        .iter()
        .map(|link| format!("#{} {}", link.number, if link.state == PullState::Merged { "merged" } else { "closed" }));
    Some(ends.collect::<Vec<_>>().join(", "))
}

/// Whether a conversation is one to put away when its branch is merged.
fn is_wanted(db: &Db, thread: &Thread) -> Result<bool> {
    let has_own = !thread.pinned && !thread.archived && thread.parent_thread_id.is_none() && thread.branch.is_some();
    let Some(project) = thread.project_id.filter(|_| has_own) else { return Ok(false) };
    Ok(db.find::<Project>(project)?.is_some_and(|project| project.auto_archive_merged_pr != Some(false)))
}

/// Asks in a moment, if there is something to ask.
pub fn consider(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    if summary(&Pulls::of(tx, thread)?).is_some() {
        timers::set(tx, &Timer::Settled(thread), tx.now + WAIT)?;
    }
    Ok(())
}

/// What a turn that says how a watch ended also asks.
pub fn hint(tx: &mut Tx, thread: &Thread, pulls: &mut Pulls) -> Result<Option<String>> {
    if summary(pulls).is_none() || !is_wanted(tx, thread)? {
        return Ok(None);
    }
    pulls.asked = pulls.urls();
    Ok(Some(format!("Every pull request of this thread is now merged or closed. {RULE}")))
}

pub fn due(tx: &mut Tx, id: ThreadId) -> Result<()> {
    let Some(thread) = tx.find::<Thread>(id)? else { return Ok(()) };
    let mut pulls = Pulls::of(tx, id)?;
    let Some(summary) = summary(&pulls) else { return Ok(()) };
    // It is considered again at the end of whatever goes on.
    let goes_on = thread.snoozed_until.is_some()
        || thread.retry.is_some()
        || thread.wake.is_some()
        || thread.background_work.is_some()
        || thread.open_questions > 0
        || team::others_work(tx, id, &[])?
        || threads::is_busy(tx, id)?;
    let last = tx.rows::<Turn>("WHERE thread = ?1 ORDER BY queued DESC, rowid DESC LIMIT 1", [id])?.pop();
    let ended = last.filter(|turn| turn.status == TurnStatus::Done).and_then(|turn| turn.finished_at);
    if goes_on || ended.is_none_or(|at| at + RECENT < tx.now) || !is_wanted(tx, &thread)? {
        return Ok(());
    }
    if mochis::holds(tx, id, mochis::Source::Pulls)? {
        return Ok(());
    }
    pulls.asked = pulls.urls();
    pulls.put(tx, id)?;
    let text = format!(
        "Boite: every pull request of this thread is now merged or closed ({summary}).\n{RULE}\nAnswer in one short \
         line: what remains when you keep it open, a few words otherwise."
    );
    turns::go_on(tx, id, Operation::PullRequest, text, &format!("Is this thread done? {summary}"))
}
