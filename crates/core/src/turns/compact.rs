//! Making room in the window of an agent: a turn in which it sums up the conversation, asked for by a person or by the
//! settings.

use super::{active, alone, check, pump};
use crate::{
    error::{Result, refuse},
    settings::settings,
    store::{Db, Tx},
    timers::{self, Timer},
};
use api::{
    ThreadId,
    settings::{AutoCompact, Moment},
    threads::{CompactParams, Thread, ThreadStatus},
    turns::{Operation, Turn},
};
use std::time::Duration;

/// A person who goes on at once comes first.
const PAUSE: Duration = Duration::from_secs(2);
/// Below this, there is nothing to gain at a moment that is only convenient.
const WORTH_IT: u64 = 64_000;

pub fn compact(tx: &mut Tx, asked: CompactParams) -> Result<Turn> {
    let thread = tx.get::<Thread>(asked.thread_id)?;
    check(tx, &thread, asked.expected_selection_version)?;
    if thread.session_id.is_none() {
        refuse!("There is nothing to compact yet.");
    }
    open(tx, thread.id, "Compact context", None)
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
    if !thread.archived && active(tx, thread.id)?.is_empty() && is_full(tx, &thread)? {
        open(tx, thread.id, "Automatic compaction", Some(true))?;
    }
    Ok(())
}

/// When the agent of this conversation sums it up by itself, and what the person wants the summary to hold: its type may
/// have rules of its own.
pub fn rules(db: &Db, thread: &Thread) -> Result<(Option<u64>, Option<String>)> {
    let settings = settings(db)?;
    let own = settings.compaction_by_type;
    let own = match (thread.parent_thread_id, thread.agent_session_id) {
        (Some(_), _) => own.subagent,
        (None, Some(_)) => own.bot,
        (None, None) => own.agent,
    };
    let (limits, focus) = own
        .map_or((settings.auto_compact, settings.compaction_summary), |own| (own.auto_compact, own.compaction_summary));
    let limit = limits.and_then(|limits| limits.tokens).map(|limit| u64::from(limit.0));
    Ok((limit, focus.filter(|focus| !focus.trim().is_empty())))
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
