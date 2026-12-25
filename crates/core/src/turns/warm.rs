//! Keeping what a provider remembers of a conversation while that waits for its agents, if the settings ask for it.
//!
//! A turn that comes after the provider forgot pays for all of the conversation again. So one that ended a turn while
//! others still work for it is asked for one word shortly before that: a ping, which reads the
//! [cache](api::threads::PromptCache) and has it live as long once more. It is a turn that no person asked for, that
//! brings nothing along, and that makes way for whatever comes. A [`Wait`] counts them, from the end of a turn to the
//! first thing that speaks against another one, and [`next`] says what that can be.

use super::{active, alone, begin::is_held, check, compact, interrupt, is_stopping, last_begun, pump};
use crate::{
    error::Result,
    letters,
    logs::story,
    settings::settings,
    store::{Document, Tx},
    team,
    timers::{self, Timer},
    workflows,
};
use api::{
    ThreadId, Time,
    logs::Level,
    threads::{Thread, ThreadStatus},
    turns::{Execution, Operation, Turn, TurnStatus, Usage},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::Duration;

/// An answer of one word: it reads the cache and adds next to nothing to it.
const PROMPT: &str = "Cache keepalive: reply ok, no tools.";
const LABEL: &str = "Prompt cache kept warm";
/// What is left of the life of the cache when it is read again.
const MARGIN: Duration = Duration::from_secs(120);
/// How long it leaves to something else that is about to begin.
const LATER: Duration = Duration::from_secs(5);
const HOUR: Duration = Duration::from_secs(3600);
/// How many pings cost less than one turn without the cache, by how many seconds that lives. Of any other nobody knows
/// what it costs.
const WORTH_IT: [(u32, u32); 3] = [(3600, 20), (300, 12), (1800, 10)];

/// The time of the next ping, or why there is none.
type Next = std::result::Result<Time, String>;

/// A conversation waits for its agents.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Wait {
    /// When its last own turn ended.
    since: Time,
    pings: u32,
}

impl Document for Option<Wait> {
    const NAME: &'static str = "warm";
    type Id = ThreadId;
}

pub fn is_ping(turn: &Turn) -> bool {
    turn.execution.operation == Some(Operation::Keepalive)
}

/// A turn is over: its conversation may have to be kept warm from here on.
pub fn consider(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let id = turn.thread_id;
    let known = Option::<Wait>::of(tx, id)?;
    if is_ping(turn) {
        let Some(wait) = known else { return Ok(()) };
        return match missed(turn) {
            Some(why) => end(tx, id, &wait, &why, Some(turn)),
            None => {
                let wait = Wait { pings: wait.pings + 1, ..wait };
                match next(tx, &tx.get(id)?, &wait)? {
                    Ok(at) => plan(tx, id, wait, at),
                    Err(why) => end(tx, id, &wait, &why, None),
                }
            }
        };
    }
    if known.is_some() {
        forget(tx, id)?;
    }
    // One that was stopped or failed is for its person to look at.
    if turn.status != TurnStatus::Done || settings(tx)?.cache_keepalive.is_none() {
        return Ok(());
    }
    let wait = Wait { since: turn.finished_at.unwrap_or(tx.now), pings: 0 };
    // Most have nobody to wait for, which is worth no line.
    next(tx, &tx.get(id)?, &wait)?.map_or(Ok(()), |at| plan(tx, id, wait, at))
}

fn plan(tx: &mut Tx, id: ThreadId, wait: Wait, at: Time) -> Result<()> {
    timers::set(tx, &Timer::Warm(id), at)?;
    Some(wait).put(tx, id)
}

/// The time of a ping came. A turn that runs by now plans the next one as it ends.
pub fn due(tx: &mut Tx, id: ThreadId) -> Result<()> {
    let (Some(thread), Some(wait)) = (tx.find::<Thread>(id)?, Option::<Wait>::of(tx, id)?) else { return Ok(()) };
    if !active(tx, id)?.is_empty() {
        return Ok(());
    }
    match next(tx, &thread, &wait)? {
        // Its settings or its cache changed since.
        Ok(at) if at > tx.now => return timers::set(tx, &Timer::Warm(id), at),
        Ok(_) => {}
        Err(why) => return end(tx, id, &wait, &why, None),
    }
    if compact::is_planned(tx, &thread)? || compact::goes_on(tx, &thread)? || is_held(tx, &thread)? {
        return timers::set(tx, &Timer::Warm(id), tx.now + LATER);
    }
    if let Err(error) = check(tx, &thread, None) {
        let why = format!("the ping was refused: {}", error.problem().message);
        return end(tx, id, &wait, &why, None);
    }
    let turn = alone::add(tx, id, Operation::Keepalive, PROMPT.into(), LABEL)?;
    tx.edit(turn.id, |turn: &mut Turn| turn.execution.automatic = Some(true))?;
    let now = tx.now;
    tx.edit(id, |thread: &mut Thread| (thread.status, thread.updated_at) = (ThreadStatus::Queued, now))?;
    let pings = wait.pings + 1;
    let message = format!("Prompt cache keepalive ping {pings} sent");
    tx.then(move |_| {
        story::about_turn(&turn, Level::Info, ("turns", "cache-keepalive.ping"), message, json!({ "pings": pings }));
    });
    pump(tx, id)
}

fn next(tx: &Tx, thread: &Thread, wait: &Wait) -> Result<Next> {
    let Some(setting) = settings(tx)?.cache_keepalive else { return Ok(Err("the setting is off".into())) };
    let last = last_begun(tx, thread.id)?.map(|turn| turn.execution);
    let at = after(thread, last.as_ref(), wait, HOUR * setting.hours.0, tx.now);
    if at.is_ok() && !team::has_work(tx, thread.id)? && !workflows::is_at_work(tx, thread.id)? {
        return Ok(Err("no agent or workflow left to wait for".into()));
    }
    Ok(at)
}

/// The same as far as the conversation says it, with what its last turn ran on.
fn after(thread: &Thread, last: Option<&Execution>, wait: &Wait, longest: Duration, now: Time) -> Next {
    if thread.archived {
        return Err("the thread is archived".into());
    }
    // A subagent answers its parent, whose cache is the one that counts.
    if thread.parent_thread_id.is_some() {
        return Err("not a conversation of the user".into());
    }
    if thread.session_id.is_none() {
        return Err("the thread has no session to resume".into());
    }
    let Some(cache) = &thread.prompt_cache else { return Err("the thread shows no prompt cache".into()) };
    // Any other begins without one.
    if cache.model != thread.model || cache.account_id != thread.account_id {
        return Err("the cache is of another model or account".into());
    }
    if last.is_some_and(|last| (&last.effort, &last.speed) != (&thread.effort, &thread.speed)) {
        return Err("the thread's effort or speed changed since its last turn".into());
    }
    let life = cache.ttl_seconds;
    let Some((_, most)) = WORTH_IT.into_iter().find(|(known, _)| *known == life) else {
        return Err(format!("no known break-even for a {life} s cache"));
    };
    if wait.pings >= most {
        return Err(format!("the cap of {most} pings for one wait is reached"));
    }
    let lapses = cache.at + Duration::from_secs(life.into());
    if lapses <= now {
        return Err("the cache already lapsed".into());
    }
    let at = lapses - MARGIN;
    if at > wait.since + longest {
        return Err(format!("the {} h of the setting are over", longest.as_secs() / HOUR.as_secs()));
    }
    Ok(at)
}

/// Why a ping was the last one. When less than half of what it sent was in the cache, it was written again, or paid for
/// as if it were new.
fn missed(turn: &Turn) -> Option<String> {
    if turn.status != TurnStatus::Done {
        let how = json!(turn.status);
        return Some(format!("the ping ended {}", how.as_str().unwrap_or_default()));
    }
    let Usage { input_tokens, cache_read_tokens: read, cache_write_tokens: written, .. } =
        turn.usage.unwrap_or_default();
    match input_tokens + read + written {
        0 => Some("the ping reported no usage".into()),
        sent if read * 2 >= sent => None,
        sent => Some(format!("the ping missed the cache ({read} of {sent} tokens read, {written} written)")),
    }
}

/// Whether a ping is under way for whom something has come. It is stopped then, and its end has that read.
pub fn makes_way(tx: &mut Tx, id: ThreadId) -> Result<bool> {
    let Some(ping) = active(tx, id)?.into_iter().next().filter(is_ping) else { return Ok(false) };
    if !letters::waits(tx, id)? && !workflows::tells(tx, id)? {
        return Ok(false);
    }
    if let Some(wait) = Option::<Wait>::of(tx, id)? {
        end(tx, id, &wait, "a result came in", Some(&ping))?;
    }
    if !is_stopping(tx, id)? {
        interrupt(tx, &ping)?;
    }
    Ok(true)
}

/// Its person stopped a conversation in which nothing ran.
pub fn stopped(tx: &mut Tx, id: ThreadId) -> Result<()> {
    Option::<Wait>::of(tx, id)?.map_or(Ok(()), |wait| end(tx, id, &wait, "the thread was stopped", None))
}

fn end(tx: &mut Tx, id: ThreadId, wait: &Wait, why: &str, ping: Option<&Turn>) -> Result<()> {
    forget(tx, id)?;
    let message = format!("Prompt cache keepalive ended: {why}");
    let (data, ping) = (json!({ "reason": why, "pings": wait.pings }), ping.cloned());
    tx.then(move |_| {
        let name = ("turns", "cache-keepalive.ended");
        match ping {
            Some(ping) => story::about_turn(&ping, Level::Info, name, message, data),
            None => story::about(id, Level::Info, name, message, data),
        }
    });
    Ok(())
}

fn forget(tx: &mut Tx, id: ThreadId) -> Result<()> {
    timers::unset(tx, &Timer::Warm(id))?;
    Option::<Wait>::forget(tx, id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{threads::blank, turns::execution};
    use api::{
        AccountId,
        accounts::{Account, AccountStatus},
        threads::{CacheSource, PromptCache},
    };

    /// A conversation whose cache lives so many seconds from now on, and a wait that begins.
    fn waits(ttl_seconds: u32) -> (Thread, Wait) {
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
        thread.session_id = Some("one".into());
        let (model, account_id) = (thread.model.clone(), account.id);
        let source = CacheSource::Documented;
        let cache = PromptCache { at: now, ttl_seconds, max_seconds: None, source, read_tokens: 0, model, account_id };
        thread.prompt_cache = Some(cache);
        (thread, Wait { since: now, pings: 0 })
    }

    #[test]
    fn a_ping_comes_shortly_before_the_cache_lapses() {
        let (thread, wait) = waits(300);
        let when = |thread: &Thread, wait: &Wait, now| after(thread, Some(&execution(thread)), wait, HOUR, Time(now));
        assert_eq!(when(&thread, &wait, 0), Ok(Time(180_000)));
        assert_eq!(when(&thread, &wait, 299_999), Ok(Time(180_000)));
        assert_eq!(when(&thread, &wait, 300_000), Err("the cache already lapsed".into()));
        assert_eq!(when(&waits(3600).0, &wait, 0), Ok(Time(3_480_000)));
        let of = |pings| when(&thread, &Wait { pings, ..wait }, 0);
        assert_eq!((of(11), of(12)), (Ok(Time(180_000)), Err("the cap of 12 pings for one wait is reached".into())));
        assert_eq!(when(&waits(600).0, &wait, 0), Err("no known break-even for a 600 s cache".into()));
        // As long as its person allowed, from the last turn that was its own.
        let since = |since| when(&thread, &Wait { since: Time(since), pings: 0 }, 0);
        assert_eq!(since(180_000 - 3_600_000), Ok(Time(180_000)));
        assert_eq!(since(179_999 - 3_600_000), Err("the 1 h of the setting are over".into()));
    }

    #[test]
    fn a_conversation_that_changed_since_is_not_pinged() {
        let (thread, wait) = waits(300);
        let last = execution(&thread);
        let why = |change: fn(&mut Thread)| {
            let mut changed = thread.clone();
            change(&mut changed);
            after(&changed, Some(&last), &wait, HOUR, Time(0)).unwrap_err()
        };
        assert_eq!(why(|thread| thread.archived = true), "the thread is archived");
        assert_eq!(why(|thread| thread.parent_thread_id = Some(ThreadId::new())), "not a conversation of the user");
        assert_eq!(why(|thread| thread.session_id = None), "the thread has no session to resume");
        assert_eq!(why(|thread| thread.prompt_cache = None), "the thread shows no prompt cache");
        assert_eq!(why(|thread| thread.model = Some("other".into())), "the cache is of another model or account");
        assert_eq!(why(|thread| thread.account_id = AccountId::new()), "the cache is of another model or account");
        let effort = "the thread's effort or speed changed since its last turn";
        assert_eq!(why(|thread| thread.effort = Some("max".into())), effort);
        assert_eq!(why(|thread| thread.speed = Some("fast".into())), effort);
    }

    #[test]
    fn a_ping_that_read_less_than_half_missed_the_cache() {
        let mut turn = super::super::new_turn(&waits(300).0, Time(0), Some(Operation::Keepalive));
        assert_eq!(missed(&turn).unwrap(), "the ping ended queued");
        turn.status = TurnStatus::Done;
        assert_eq!(missed(&turn).unwrap(), "the ping reported no usage");
        let mut used = |input_tokens, cache_read_tokens, cache_write_tokens| {
            turn.usage = Some(Usage { input_tokens, cache_read_tokens, cache_write_tokens, ..Usage::default() });
            missed(&turn)
        };
        assert_eq!((used(10, 90_000, 200), used(50, 100, 50)), (None, None));
        assert_eq!(used(10, 0, 990).unwrap(), "the ping missed the cache (0 of 1000 tokens read, 990 written)");
        assert_eq!(used(51, 100, 50).unwrap(), "the ping missed the cache (100 of 201 tokens read, 50 written)");
    }
}
