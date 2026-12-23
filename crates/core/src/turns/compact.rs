//! Making room in the window of an agent: a turn in which it sums up the conversation, asked for by a person or by the
//! settings.
//!
//! The settings name a size, and moments at which nobody waits for it: the end of a turn, or the last minute in which
//! the provider still reads the conversation [from its cache](api::threads::PromptCache). What applies is asked [when] a turn ended
//! well, and again when that moment came, for anything can have changed by then.

use super::{active, alone, check, last_begun, pump};
use crate::{
    App, accounts,
    error::{Error, Result, log, refuse},
    goals, letters,
    settings::settings,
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
const MARGIN: Duration = Duration::from_secs(60);
/// Below this, there is nothing to gain at a moment that is only convenient.
const WORTH_IT: u64 = 64_000;
/// The same just before a cache lapses, unless the settings say otherwise.
const WORTH_THE_CACHE: u64 = 100_000;
/// And how long that cache lives at least: a person still reads the answer when a short one lapses.
const LONG_ENOUGH: u32 = 3600;

pub fn compact(tx: &mut Tx, asked: CompactParams) -> Result<Turn> {
    let thread = tx.get::<Thread>(asked.thread_id)?;
    check(tx, &thread, asked.expected_selection_version)?;
    accounts::check_login(tx, thread.account_id)?;
    if thread.session_id.is_none() {
        let why = "this thread has no native session to compact: say something in it first";
        return Err(Error::Because(why.into(), json!({ "threadId": thread.id })));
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

/// A turn is over: its conversation may be compacted later, if nothing else happens in it.
pub fn consider(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    match when(tx, &tx.get(thread)?)? {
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
    match when(tx, &thread)? {
        Some(at) if at > tx.now => timers::set(tx, &Timer::Compact(id), at),
        Some(_) if needs_list(tx, &thread)? => Ok(()),
        Some(_) => open(tx, id, "Automatic compaction", Some(true)).map(drop),
        None => Ok(()),
    }
}

/// Whether something is about to begin a turn here by itself, which does not wait for this.
fn goes_on(tx: &Tx, thread: &Thread) -> Result<bool> {
    let wakes = thread.wake.as_ref().is_some_and(|wake| wake.at <= tx.now);
    Ok(wakes || thread.retry.is_some() || letters::waits(tx, thread.id)? || goals::goes_on(tx, thread.id)?)
}

/// How full an agent that sums up by itself may let its window become, and whether it may do so beside its answer.
pub fn limits(db: &Db, thread: &Thread) -> Result<(Option<u64>, bool)> {
    let (rule, beside) = rules(db, thread)?;
    Ok((rule.and_then(|rule| rule.tokens).map(|limit| limit.0.into()), beside))
}

fn rule(db: &Db, thread: &Thread) -> Result<Option<AutoCompact>> {
    Ok(rules(db, thread)?.0)
}

/// The rule for a conversation, whose kind may have one of its own, and whether it is summed up beside its work.
fn rules(db: &Db, thread: &Thread) -> Result<(Option<AutoCompact>, bool)> {
    let settings = settings(db)?;
    let own = settings.compaction_by_type;
    let own = match (thread.parent_thread_id, thread.agent_session_id) {
        (Some(_), _) => own.subagent,
        (None, Some(_)) => own.bot,
        (None, None) => own.agent,
    };
    let common = (settings.auto_compact, settings.background_compaction);
    Ok(own.map_or(common, |own| (own.auto_compact, own.background_compaction)))
}

fn tokens(thread: &Thread) -> Option<u64> {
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
    let Some(ended) = last_begun(db, thread.id)?.filter(is_done).and_then(|turn| turn.finished_at) else {
        return Ok(None);
    };
    let is_now = is_convenient(&rule, tokens(thread), thread.background_work.is_some());
    Ok(if is_now { Some(ended + PAUSE) } else { before_expiry(&rule, thread) })
}

/// Whether a conversation is to be compacted as soon as it rests, with something left running or not.
fn is_convenient(rule: &AutoCompact, tokens: Option<u64>, left_running: bool) -> bool {
    let limit = rule.tokens.map(|limit| u64::from(limit.0));
    let moment = if left_running { Moment::Background } else { Moment::TurnEnd };
    let near = limit.map_or(0, |limit| WORTH_IT.max(limit / 5 * 4));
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
        thread.context = Some(Context { tokens: 100_000, window: None, at: now, pending: None });
        let minutes = |minutes: u64| Some(now + Duration::from_secs(60 * minutes));
        assert_eq!(before_expiry(&chosen, &thread), minutes(59));

        let any = AutoCompact {
            cache_expiry_min_tokens: Some(None),
            cache_expiry_min_cache_seconds: Some(None),
            ..chosen.clone()
        };
        thread.context = Some(Context { tokens: 99_999, window: None, at: now, pending: None });
        assert_eq!((before_expiry(&chosen, &thread), before_expiry(&any, &thread)), (None, minutes(59)));
        thread.context = Some(Context { tokens: 100_000, window: None, at: now, pending: None });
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
