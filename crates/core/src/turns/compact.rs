//! Making room in the window of an agent: a turn in which it sums up the conversation, asked for by a person or by the
//! settings.
//!
//! The settings name a size, and moments at which nobody waits for it: the end of a turn, or the last minute in which
//! the provider still reads the conversation [from its cache](api::threads::PromptCache). What applies is asked [when] a turn ended
//! well, and again when that moment came, for anything can have changed by then.

use super::{active, alone, check, copies, last_own, pump, refuse_second};
use crate::{
    App, accounts,
    error::{Error, Result, log, refuse},
    goals, letters,
    providers::codex,
    settings::{compaction, limit, settings},
    store::{Db, Document, Tx},
    threads::{Slash, commands},
    timers::{self, Timer},
};
use agents::Protocol;
use api::{
    ThreadId, Time,
    settings::{AutoCompact, Moment},
    threads::{CompactParams, Thread, ThreadStatus},
    turns::{Operation, Turn, TurnStatus},
};
use serde_json::json;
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
/// What is left of the life of a cache when a conversation is compacted for it.
pub const MARGIN: Duration = Duration::from_secs(60);
/// Below this, there is nothing to gain at a moment that is only convenient.
const WORTH_IT: u64 = 64_000;
/// The same just before a cache lapses, unless the settings say otherwise.
const WORTH_THE_CACHE: u64 = 100_000;
/// And how long that cache lives at least: a person still reads the answer when a short one lapses.
const LONG_ENOUGH: u32 = 3600;

pub fn compact(tx: &mut Tx, asked: CompactParams) -> Result<Turn> {
    let thread = tx.get::<Thread>(asked.thread_id)?;
    check(tx, &thread, asked.expected_selection_version)?;
    // Two devices may ask at once, and each time is paid for.
    refuse_second(tx, &thread)?;
    accounts::check_login(tx, thread.account_id)?;
    if thread.session_id.is_none() {
        let why = "this thread has no native session to compact: say something in it first";
        return Err(Error::Because(why.into(), json!({ "threadId": thread.id })));
    }
    if needs_list(tx.app, tx, &thread)? {
        refuse!("this agent has not listed its commands yet");
    }
    open(tx, thread.id, "Compact context", None)
}

fn speaks_acp(app: &App, thread: &Thread) -> bool {
    app.providers.get(&thread.provider_id).is_ok_and(|provider| provider.protocol == Some(Protocol::Acp))
}

/// An agent of that protocol says which commands it has once its session is ready.
pub fn needs_list(app: &App, db: &Db, thread: &Thread) -> Result<bool> {
    Ok(speaks_acp(app, thread) && !Slash::is_there(db, thread.id)?)
}

/// What to ask an agent for that listed its commands without `/compact`.
pub fn in_words(app: &App, db: &Db, thread: &Thread) -> Result<Option<String>> {
    if !speaks_acp(app, thread) || !Slash::is_there(db, thread.id)? {
        return Ok(None);
    }
    let has_its_own = commands(db, thread.id)?.iter().any(|command| command.name == "compact");
    let wishes = compaction(&settings(db)?, thread).compaction_summary;
    let wishes = wishes.map(|wishes| format!("\n\nThe user's instructions for this summary:\n{wishes}"));
    Ok((!has_its_own).then(|| SUMMARY.to_string() + &wishes.unwrap_or_default()))
}

fn open(tx: &mut Tx, thread: ThreadId, label: &str, automatic: Option<bool>) -> Result<Turn> {
    let turn = alone::add(tx, thread, Operation::Compact, "/compact".into(), label)?;
    tx.edit(turn.id, |turn: &mut Turn| turn.execution.automatic = automatic)?;
    if active(tx, thread)?.len() == 1 {
        let now = tx.now;
        tx.edit(thread, |thread: &mut Thread| (thread.status, thread.updated_at) = (ThreadStatus::Queued, now))?;
    }
    pump(tx, thread)?;
    tx.get(turn.id)
}

/// A turn is over: its conversation may be compacted later, if nothing else happens in it.
pub fn consider(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    match soonest(tx, &tx.get(thread)?)? {
        Some(at) => timers::set(tx, &Timer::Compact(thread), at),
        None => timers::unset(tx, &Timer::Compact(thread)),
    }
}

/// A conversation is shown that was left full, before the limit was lowered for one. It is compacted while its person
/// reads.
pub fn shown(app: &'static App, thread: ThreadId) {
    let is_left_full = app.read(|view| {
        let Some(thread) = view.find::<Thread>(thread)? else { return Ok(false) };
        let limit = rule(view, &thread)?.and_then(|rule| rule.tokens);
        let is_full = limit.is_some_and(|limit| tokens(&thread) >= Some(limit.0.into()));
        Ok(is_full && thread.status == ThreadStatus::Idle && when(view, &thread)?.is_some())
    });
    let done =
        is_left_full.and_then(|is_left_full| if is_left_full { app.write(|tx| consider(tx, thread)) } else { Ok(()) });
    if let Err(error) = done {
        log!("{thread}: could not be compacted as it was shown: {error:?}");
    }
}

pub fn due(tx: &mut Tx, id: ThreadId) -> Result<()> {
    let Some(thread) = tx.find::<Thread>(id)? else { return Ok(()) };
    // What cannot run, or runs elsewhere, has nobody to tell that to here.
    if !active(tx, id)?.is_empty() || goes_on(tx, &thread)? || check(tx, &thread, None).is_err() {
        return Ok(());
    }
    match soonest(tx, &thread)? {
        Some(at) if at > tx.now => timers::set(tx, &Timer::Compact(id), at),
        Some(_) if copies::stands_in(tx, &thread)? || makes_room(tx, &thread)? => Ok(()),
        // The time of a copy that is none any more says nothing of a turn.
        Some(_) if when(tx, &thread)?.is_none_or(|at| at > tx.now) => Ok(()),
        Some(_) if needs_list(tx.app, tx, &thread)? => Ok(()),
        Some(_) => open(tx, id, "Automatic compaction", Some(true)).map(drop),
        None => Ok(()),
    }
}

/// Whether the agent sums up by itself beside its work, for which it has from near the limit until there.
fn makes_room(tx: &Tx, thread: &Thread) -> Result<bool> {
    let provider = tx.app.providers.get(&thread.provider_id)?;
    let rules = compaction(&settings(tx)?, thread);
    let Some(limit) = limit(&rules).filter(|_| provider.protocol == Some(Protocol::Codex)) else { return Ok(false) };
    let is_near = tokens(thread).is_some_and(|tokens| (near(limit)..limit).contains(&tokens));
    Ok(is_near && codex::starts_at(tx, &provider, thread, &rules)?.is_some())
}

/// The moment to compact it, in a turn or by a copy that is ready: not while a person may go on at once.
fn soonest(tx: &Tx, thread: &Thread) -> Result<Option<Time>> {
    let own = when(tx, thread)?;
    let limit = limit(&compaction(&settings(tx)?, thread));
    if !copies::is_ripe(tx, thread, limit) {
        return Ok(own);
    }
    let rested = last_own(tx, thread.id)?.and_then(|turn| turn.finished_at).map_or(tx.now, |ended| ended + PAUSE);
    Ok(Some(own.map_or(rested, |own| own.min(rested))))
}

/// Whether a conversation at rest is about to be compacted, which comes before keeping it [warm](super::warm).
pub fn is_planned(tx: &Tx, thread: &Thread) -> Result<bool> {
    Ok(timers::is_set(tx, &Timer::Compact(thread.id))? && soonest(tx, thread)?.is_some())
}

/// Whether something is about to begin a turn here by itself, which does not wait for this.
pub fn goes_on(tx: &Tx, thread: &Thread) -> Result<bool> {
    let wakes = thread.wake.as_ref().is_some_and(|wake| wake.at <= tx.now);
    Ok(wakes || thread.retry.is_some() || letters::waits(tx, thread.id)? || goals::goes_on(tx, thread.id)?)
}

/// When a conversation is made shorter.
fn rule(db: &Db, thread: &Thread) -> Result<Option<AutoCompact>> {
    Ok(compaction(&settings(db)?, thread).auto_compact)
}

pub fn tokens(thread: &Thread) -> Option<u64> {
    thread.context.as_ref().map(|context| context.tokens)
}

/// The moment to compact a conversation, if nothing happens in it until then.
fn when(db: &Db, thread: &Thread) -> Result<Option<Time>> {
    let Some(rule) = rule(db, thread)?.filter(|_| !thread.archived && thread.session_id.is_some()) else {
        return Ok(None);
    };
    // One that was stopped or failed is for its person to look at, and a compaction that did not free enough would be
    // followed by another for ever.
    let is_done = |turn: &Turn| turn.status == TurnStatus::Done && turn.execution.operation != Some(Operation::Compact);
    let Some(ended) = last_own(db, thread.id)?.filter(is_done).and_then(|turn| turn.finished_at) else {
        return Ok(None);
    };
    let is_now = is_convenient(&rule, tokens(thread), thread.background_work.is_some());
    Ok(if is_now { Some(ended + PAUSE) } else { before_expiry(&rule, thread) })
}

/// From where on a conversation is near its limit.
pub fn near(limit: u64) -> u64 {
    WORTH_IT.max(limit / 5 * 4)
}

/// Whether a conversation is to be compacted as soon as it rests, with something left running or not.
fn is_convenient(rule: &AutoCompact, tokens: Option<u64>, left_running: bool) -> bool {
    let limit = rule.tokens.map(|limit| u64::from(limit.0));
    let moment = if left_running { Moment::Background } else { Moment::TurnEnd };
    let near = limit.map_or(0, near);
    let is_full = limit.is_some_and(|limit| tokens >= Some(limit));
    is_full || rule.moments.0.contains(&moment) && tokens.unwrap_or(0) >= near
}

/// Just before the provider forgets the conversation, for a tenth of what it costs just after. A mochi that nobody woke
/// until then does it unasked: its next wake would pay for all of it again.
fn before_expiry(rule: &AutoCompact, thread: &Thread) -> Option<Time> {
    let cache = thread.prompt_cache.as_ref()?;
    let is_asked = rule.moments.0.contains(&Moment::CacheExpiry);
    let is_mochi = thread.agent_session_id.is_some() && thread.parent_thread_id.is_none();
    let is_its_own = cache.model == thread.model && cache.account_id == thread.account_id;
    let least = rule.cache_expiry_min_tokens.map_or(Some(WORTH_THE_CACHE), |least| least.map(|least| least.0.into()));
    let shortest = rule.cache_expiry_min_cache_seconds.map_or(Some(LONG_ENOUGH), |least| least.map(|least| least.0));
    let is_worth_it = least.is_none_or(|least| tokens(thread) >= Some(least))
        && shortest.is_none_or(|shortest| cache.ttl_seconds >= shortest);
    let life = Duration::from_secs(cache.ttl_seconds.into());
    ((is_asked || is_mochi) && is_its_own && is_worth_it).then(|| cache.at + life.saturating_sub(MARGIN))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::threads::blank;
    use api::{
        AccountId, MochiSessionId,
        accounts::{Account, AccountStatus},
        rules::{Items, Whole},
        threads::{CacheSource, Context, PromptCache},
    };

    fn rule(tokens: Option<u32>, moments: &[Moment]) -> AutoCompact {
        AutoCompact { tokens: tokens.map(Whole), moments: Items(moments.to_vec()), ..AutoCompact::default() }
    }

    #[test]
    fn a_convenient_moment_comes_before_the_limit() {
        let (end, background) = (Moment::TurnEnd, Moment::Background);
        let is = |limit, moments: &[Moment], tokens, left| is_convenient(&rule(limit, moments), tokens, left);
        assert!(!is(None, &[Moment::CacheExpiry], Some(900_000), true));
        assert!(!is(Some(200_000), &[], Some(199_999), false) && is(Some(200_000), &[], Some(200_000), false));
        assert!(!is(Some(200_000), &[end], Some(159_999), false) && is(Some(200_000), &[end], Some(160_000), false));
        assert!(is(Some(50_000), &[end], Some(50_000), false) && !is(Some(50_000), &[end], Some(49_999), false));
        assert!(is(None, &[background], Some(5), true) && !is(None, &[background], Some(5), false));
        assert!(is(None, &[end], None, false) && !is(Some(200_000), &[end], None, false));
    }

    #[test]
    fn a_conversation_is_compacted_a_minute_before_its_cache_lapses() {
        let now = Time(0);
        let account = Account {
            id: AccountId::new(),
            provider_id: "echo".into(),
            label: "Echo".into(),
            isolation_dir: None,
            status: AccountStatus::Ok,
            identity: None,
            created_at: now,
            login_revision: None,
        };
        let mut thread = blank(now, &account, "/".into());
        let chosen = rule(None, &[Moment::CacheExpiry]);
        assert_eq!(before_expiry(&chosen, &thread), None);

        let cache = PromptCache {
            at: now,
            ttl_seconds: 3600,
            max_seconds: None,
            source: CacheSource::Reported,
            read_tokens: 0,
            model: None,
            account_id: account.id,
        };
        thread.prompt_cache = Some(cache.clone());
        thread.context = Some(Context { tokens: 100_000, window: None, at: now, ..Context::default() });
        let minutes = |minutes: u64| Some(now + Duration::from_secs(60 * minutes));
        assert_eq!(before_expiry(&chosen, &thread), minutes(59));

        let any = AutoCompact {
            cache_expiry_min_tokens: Some(None),
            cache_expiry_min_cache_seconds: Some(None),
            ..chosen.clone()
        };
        thread.context = Some(Context { tokens: 99_999, window: None, at: now, ..Context::default() });
        assert_eq!((before_expiry(&chosen, &thread), before_expiry(&any, &thread)), (None, minutes(59)));
        thread.context = Some(Context { tokens: 100_000, window: None, at: now, ..Context::default() });
        thread.prompt_cache = Some(PromptCache { ttl_seconds: 300, ..cache.clone() });
        assert_eq!((before_expiry(&chosen, &thread), before_expiry(&any, &thread)), (None, minutes(4)));

        thread.prompt_cache = Some(cache.clone());
        let not_asked = rule(None, &[Moment::TurnEnd]);
        assert_eq!(before_expiry(&not_asked, &thread), None);
        thread.agent_session_id = Some(MochiSessionId::new());
        assert_eq!(before_expiry(&not_asked, &thread), minutes(59));
        thread.parent_thread_id = Some(thread.id);
        assert_eq!(before_expiry(&not_asked, &thread), None);
        thread.prompt_cache = Some(PromptCache { model: Some("another".into()), ..cache });
        assert_eq!(before_expiry(&any, &thread), None);
    }
}
