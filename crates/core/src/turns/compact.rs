//! Making room in the window of an agent: a turn in which it sums up the conversation, asked for by a person or by the
//! settings.

use super::{active, alone, check, pump};
use crate::{
    App,
    error::{Result, refuse},
    settings::settings,
    store::{Db, Document, Tx},
    threads::{Slash, commands},
    timers::{self, Timer},
};
use agents::Protocol;
use api::{
    ThreadId,
    settings::{AutoCompact, Moment},
    threads::{CompactParams, Thread, ThreadStatus},
    turns::{Operation, Turn},
};
use std::time::Duration;

/// A person who goes on at once comes first.
const PAUSE: Duration = Duration::from_secs(2);
/// What an agent is asked for that has no `/compact`. The wishes of the person come after it.
const SUMMARY: &str = "Boite is compacting this conversation. Your session ends after this answer: a new one starts \
    from the summary you write now, followed by the messages that come after it. Do not call any tool and do not go on \
    with the work.

Write a detailed summary of the conversation so far, complete enough that the new session can continue without the \
    earlier messages:
1. The user's requests and intent, with every explicit instruction, constraint and preference, quoted where the wording \
    matters.
2. Key technical concepts, decisions taken and why.
3. Files and code examined or changed, with their paths and the snippets the next steps need.
4. Errors met and how they were fixed, and what the user corrected.
5. What is done, what is left, the work in progress at this moment and the exact next step.

Answer with the summary only.";
/// Below this, there is nothing to gain at a moment that is only convenient.
const WORTH_IT: u64 = 64_000;

pub fn compact(tx: &mut Tx, asked: CompactParams) -> Result<Turn> {
    let thread = tx.get::<Thread>(asked.thread_id)?;
    check(tx, &thread, asked.expected_selection_version)?;
    if thread.session_id.is_none() {
        refuse!("There is nothing to compact yet.");
    }
    if needs_list(tx, &thread)? {
        refuse!("this agent has not listed its commands yet");
    }
    open(tx, thread.id, "Compact context", None)
}

fn speaks_acp(app: &App, thread: &Thread) -> bool {
    app.providers.get(&thread.provider_id).is_ok_and(|provider| provider.protocol == Some(Protocol::Acp))
}

/// An agent of that protocol says which commands it has once its session is ready.
fn needs_list(tx: &Tx, thread: &Thread) -> Result<bool> {
    Ok(speaks_acp(tx.app, thread) && !Slash::is_there(tx, thread.id)?)
}

/// What to ask an agent for that listed its commands without `/compact`.
pub fn in_words(app: &App, db: &Db, thread: &Thread) -> Result<Option<String>> {
    if !speaks_acp(app, thread) || !Slash::is_there(db, thread.id)? {
        return Ok(None);
    }
    let has_its_own = commands(db, thread.id)?.iter().any(|command| command.name == "compact");
    let wishes = settings(db)?.compaction_summary;
    let wishes = wishes.map(|wishes| format!("\n\nThe user's instructions for this summary:\n{wishes}"));
    Ok((!has_its_own).then(|| SUMMARY.to_string() + &wishes.unwrap_or_default()))
}

fn open(tx: &mut Tx, thread: ThreadId, label: &str, automatic: Option<bool>) -> Result<Turn> {
    let turn = alone::add(tx, thread, Operation::Compact, "/compact".into(), label)?;
    tx.edit(turn.id, |turn: &mut Turn| turn.execution.automatic = automatic)?;
    if active(tx, thread)?.len() == 1 {
        tx.edit(thread, |thread: &mut Thread| thread.status = ThreadStatus::Queued)?;
    }
    pump(tx, thread)?;
    tx.get(turn.id)
}

/// A turn ended well: its conversation is compacted in a moment, if it is full enough by then.
pub fn consider(tx: &mut Tx, turn: &Turn) -> Result<()> {
    // One that did not free enough would be followed by another, for ever.
    if turn.execution.operation != Some(Operation::Compact) && is_full(tx, &tx.get(turn.thread_id)?)? {
        timers::set(tx, &Timer::Compact(turn.thread_id), tx.now + PAUSE)?;
    }
    Ok(())
}

pub fn due(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let Some(thread) = tx.find::<Thread>(thread)? else { return Ok(()) };
    if !thread.archived && active(tx, thread.id)?.is_empty() && is_full(tx, &thread)? && !needs_list(tx, &thread)? {
        open(tx, thread.id, "Automatic compaction", Some(true))?;
    }
    Ok(())
}

fn is_full(db: &Db, thread: &Thread) -> Result<bool> {
    let Some(context) = &thread.context else { return Ok(false) };
    let Some(rule) = settings(db)?.auto_compact else { return Ok(false) };
    Ok(threshold(&rule, thread.background_work.is_some()).is_some_and(|threshold| context.tokens >= threshold))
}

/// How full a window may be after a turn, which may have left something running.
fn threshold(rule: &AutoCompact, left_running: bool) -> Option<u64> {
    let limit = rule.tokens.map(|limit| u64::from(limit.0));
    let convenient = rule.moments.0.iter().any(|moment| match moment {
        Moment::TurnEnd => true,
        Moment::Background => left_running,
        // This core does not know that moment yet.
        Moment::CacheExpiry => false,
    });
    let near = convenient.then(|| limit.map_or(WORTH_IT, |limit| WORTH_IT.max(limit / 5 * 4)));
    limit.into_iter().chain(near).min()
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::rules::{Items, Whole};

    #[test]
    fn a_convenient_moment_comes_before_the_limit() {
        let rule = |tokens: Option<u32>, moments: &[Moment]| AutoCompact {
            tokens: tokens.map(Whole),
            moments: Items(moments.to_vec()),
            ..AutoCompact::default()
        };
        let (end, background) = (Moment::TurnEnd, Moment::Background);
        assert_eq!(threshold(&rule(None, &[Moment::CacheExpiry]), true), None);
        assert_eq!(threshold(&rule(Some(200_000), &[]), false), Some(200_000));
        assert_eq!(threshold(&rule(Some(200_000), &[end]), false), Some(160_000));
        assert_eq!(threshold(&rule(Some(50_000), &[end]), false), Some(50_000));
        assert_eq!(threshold(&rule(None, &[background]), true), Some(WORTH_IT));
        assert_eq!(threshold(&rule(None, &[background]), false), None);
    }
}
