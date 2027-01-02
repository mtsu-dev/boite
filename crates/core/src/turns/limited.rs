//! What becomes of a conversation whose plan is used up: it goes on once the plan is back, if the settings say so, or
//! once a person chose something that has room.

use super::{
    ends::can_resume,
    resets,
    resume::{First, Trouble, after_a_limit, give_up, note, plan, take_up},
    stop::stay,
};
use crate::{
    App,
    error::{Result, log},
    limits::{
        Haste,
        room::{self, Room},
    },
    mochis,
    settings::settings,
    store::{Document, Tx},
    team::{self, far},
    timers::{self, Timer},
};
use agents::Failure;
use api::{
    AccountId, ThreadId, Time, TurnId,
    threads::Thread,
    turns::{Recovery, RecoveryKind, Retry, RetryKind, Turn},
};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// A plan is back a little after its provider says so.
const MARGIN: Duration = Duration::from_secs(60);
/// Wait longer each time when a plan that should be back still refuses the same window.
const AFTER_RESET: [Duration; 3] =
    [Duration::from_secs(2 * 60), Duration::from_secs(5 * 60), Duration::from_secs(15 * 60)];
/// One resume once the window resets, then the retries in [`AFTER_RESET`].
const TRIES: usize = 1 + AFTER_RESET.len();
/// Two resets this close are the same one, in milliseconds.
const SAME_RESET: u64 = 120_000;
/// Minimum gap between two conversations that resume after a limit, so they do not all wake at once.
const STAGGER: i64 = 5_000;
/// How long whoever pays has to say how things stand, before it is asked again.
const ASKED: Duration = Duration::from_secs(60);
const NO_QUOTA: &str = "The selected account or model has no confirmed quota left.";
/// The conversations that wait for the limit of a plan to end.
const LIMITED: &str = "INDEXED BY threads_unsettled WHERE data ->> '$.retry.kind' = 'usage-limit'";
/// How often a plan that somebody waits for is read, when nobody else has it read.
const LOOK: Duration = Duration::from_secs(15 * 60);
/// How often a conversation believes a reading that says its plan is back before the time its provider gave.
const EARLY: usize = 3;
const UNWANTED: &str = "the parent no longer accepts the subagent resume";

/// When and which conversation last resumed after a usage limit, so overdue timers of other threads still wake apart.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Pace {
    last: Option<Time>,
    thread: Option<ThreadId>,
}

impl Document for Pace {
    const NAME: &'static str = "limit-pace";
    type Id = &'static str;
}

/// How a conversation goes on before the reset that it was told to wait for, once a reading says that there is room.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Ahead {
    /// The windows that a reading showed used up while it waits. Without one, a reading that shows room only says that
    /// it does not know what its provider refuses.
    spent: Option<Vec<String>>,
    /// How many times it did, which counts until the last of the resets that it did not wait for.
    tries: usize,
    until: Option<Time>,
    /// The last of them, which still counts if it is refused all the same.
    reset: Option<Time>,
}

/// What to plan next for a limit window, before staggering against other conversations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Next {
    at: Time,
    resets_at: Time,
    attempt: usize,
    reset: Option<Time>,
    tries: usize,
}

fn same_window(before: Time, reset: Time) -> bool {
    before.0.abs_diff(reset.0) <= SAME_RESET
}

/// Decides when to try again for a limit window, or gives up (`None`).
///
/// A refusal for the window we already resumed after (repeated future or past reset, or no newer window) gets three
/// tries after 2, 5 and 15 minutes from `now`, then stops. So does a reset that is almost now: "retry in 30 s" is said
/// again at each refusal, and would start the count over without end. Any later window waits for `reset + MARGIN` with
/// a fresh try count.
fn decide(now: Time, before: Option<Time>, tries: usize, reset: Option<Time>) -> Option<Next> {
    let is_near = |reset: Time| reset.0 - now.0 <= SAME_RESET as i64;
    match (before, reset) {
        (Some(before), reset) if reset.is_none_or(|reset| same_window(before, reset) || is_near(reset)) => {
            let delay = *AFTER_RESET.get(tries)?;
            Some(Next { at: now + delay, resets_at: before, attempt: tries + 2, reset: Some(before), tries: tries + 1 })
        }
        (_, Some(reset)) if reset > now => {
            Some(Next { at: reset + MARGIN, resets_at: reset, attempt: 1, reset: None, tries: 0 })
        }
        _ => None,
    }
}

/// Moves `at` past any other conversation already planned to resume within [`STAGGER`] of it.
fn spread_from(taken: &mut [i64], mut at: Time) -> Time {
    taken.sort_unstable();
    for &other in taken.iter() {
        if other - at.0 >= STAGGER {
            break;
        }
        if at.0 - other < STAGGER {
            at = Time(other + STAGGER);
        }
    }
    at
}

fn spread(tx: &Tx, thread: ThreadId, at: Time) -> Result<Time> {
    let sql = format!("SELECT data ->> '$.retry.at' FROM threads {LIMITED} AND id <> ?1");
    let mut taken: Vec<i64> =
        tx.all(&sql, [thread], |row| row.get::<_, Option<i64>>(0))?.into_iter().flatten().collect();
    Ok(spread_from(&mut taken, at))
}

/// Moves a waiting limit resume to `at` (spaced from other planned resumes) and keeps `thread.retry.at` in sync.
pub fn defer(tx: &mut Tx, thread: ThreadId, at: Time) -> Result<()> {
    let at = spread(tx, thread, at)?;
    tx.edit(thread, |thread: &mut Thread| {
        if let Some(retry) = &mut thread.retry {
            retry.at = at;
        }
    })?;
    timers::set(tx, &Timer::Retry(thread), at)
}

/// Defers `thread` when another conversation resumed after a usage limit less than [`STAGGER`] ago.
fn defer_for_pace(tx: &mut Tx, thread: ThreadId) -> Result<bool> {
    let pace = Pace::of(tx, "all")?;
    let Some(last) = pace.last.filter(|_| pace.thread != Some(thread)) else { return Ok(false) };
    if last > tx.now || tx.now.0 - last.0 >= STAGGER {
        return Ok(false);
    }
    defer(tx, thread, Time(last.0 + STAGGER))?;
    Ok(true)
}

/// The plan is used up: the conversation can go on once it is back, by itself if the settings say so.
pub fn after_limit(tx: &mut Tx, turn: &Turn, why: Failure, message: &str) -> Result<()> {
    if !can_resume(turn) {
        return Ok(());
    }
    // The reset that it did not wait for can have come while it was refused.
    let passed = |ahead: &Ahead| ahead.reset.filter(|at| *at <= tx.now);
    let before = Trouble::of(tx, turn.thread_id)?;
    let before = before.reset.or(passed(&before.ahead));
    note(tx, turn.thread_id, |trouble| (trouble.reset, trouble.ahead.spent) = (before, None))?;
    // A provider that repeats the structured reset or bare clock time we just waited for is refusing the same window,
    // even if that clock time would otherwise roll forward 24 hours.
    let same = before.and_then(|before| {
        resets::repeated(why, message, before, SAME_RESET, tx.now).filter(|reset| same_window(before, *reset))
    });
    let resets_at = same.or_else(|| resets::after(why, message, tx.now));
    let is_same = same.is_some() || resets_at.zip(before).is_some_and(|(reset, before)| same_window(before, reset));
    let future = resets_at.filter(|reset| *reset > tx.now);
    let recovery = Recovery { turn_id: turn.id, kind: RecoveryKind::UsageLimit, resets_at: Some(future), detail: None };
    tx.edit(turn.thread_id, |thread: &mut Thread| thread.recovery = Some(recovery))?;
    if !settings(tx)?.auto_resume_limited_threads {
        return Ok(());
    }
    match future.or_else(|| resets_at.filter(|_| is_same)) {
        Some(reset) => wait_for(tx, turn, Some(reset)).map(drop),
        None => ask(tx, turn, First::Reset),
    }
}

/// A turn succeeded, so any limit retry streak starts over.
pub fn cleared(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let trouble = Trouble::of(tx, thread)?;
    if trouble.reset.is_none() && trouble.limit_tries == 0 && trouble.ahead.tries == 0 {
        return Ok(());
    }
    note(tx, thread, Trouble::forget_limit).map(drop)
}

/// Goes on once the plan is back, or retries a few times if the same window still refuses. Says whether a try is planned.
fn wait_for(tx: &mut Tx, turn: &Turn, mut reset: Option<Time>) -> Result<bool> {
    let trouble = note(tx, turn.thread_id, |trouble| trouble.first = First::Nothing)?;
    // Before retrying the same window, check if a cached reading already shows a later spent window.
    if let Some(before) = trouble.reset
        && reset.is_none_or(|at| same_window(before, at))
        && let Ok(thread) = tx.get::<Thread>(turn.thread_id)
        && let Room::Spent(Some(later)) = room::known(tx, tx.app, &thread)?
        && later > tx.now
        && !same_window(before, later)
    {
        reset = Some(later);
    }
    let next = decide(tx.now, trouble.reset, trouble.limit_tries, reset);
    // It went on too early, and nothing else says when: the reset that it did not wait for still comes.
    let Some(next) = next.or_else(|| decide(tx.now, None, 0, trouble.ahead.reset)) else {
        return give_up(tx, turn.thread_id).map(|()| false);
    };
    note(tx, turn.thread_id, |trouble| {
        trouble.reset = next.reset;
        trouble.limit_tries = next.tries;
    })?;
    let shown_reset = (next.attempt == 1).then_some(next.resets_at).filter(|at| *at > tx.now);
    tx.edit(turn.thread_id, |thread: &mut Thread| {
        if let Some(recovery) = &mut thread.recovery {
            (recovery.resets_at, recovery.detail) = (Some(shown_reset), None);
        }
    })?;
    let at = spread(tx, turn.thread_id, next.at)?;
    let retry = Retry {
        kind: RetryKind::UsageLimit,
        turn_id: turn.id,
        at,
        attempt: next.attempt,
        attempts: TRIES,
        resets_at: Some(next.resets_at),
    };
    plan(tx, turn, retry)?;
    Ok(true)
}

/// The same for a turn whose end nobody was told, for it was to be tried again.
fn wait_again(tx: &mut Tx, turn: &Turn, reset: Option<Time>) -> Result<()> {
    if wait_for(tx, turn, reset)? { Ok(()) } else { stay(tx, turn.id) }
}

/// Has whoever pays say how things stand, now.
fn ask(tx: &mut Tx, turn: &Turn, first: First) -> Result<()> {
    note(tx, turn.thread_id, |trouble| trouble.first = first)?;
    let (kind, at) = (RetryKind::UsageLimit, tx.now);
    plan(tx, turn, Retry { kind, turn_id: turn.id, at, attempt: 1, attempts: 1, resets_at: None })
}

/// A person chose another account or another model. A conversation that a limit holds goes on if that one has room.
pub fn moved(tx: &mut Tx, thread: &Thread) -> Result<()> {
    let held = thread.recovery.as_ref().filter(|recovery| recovery.kind == RecoveryKind::UsageLimit);
    let Some(held) = held else { return Ok(()) };
    if !settings(tx)?.auto_resume_limited_threads || Trouble::of(tx, thread.id)?.let_be == Some(held.turn_id) {
        return Ok(());
    }
    let turn = tx.get::<Turn>(held.turn_id)?;
    note(tx, thread.id, Trouble::forget_limit)?;
    ask(tx, &turn, First::Room)
}

/// The plan of an account is back before its time.
pub fn freed(tx: &mut Tx, account: AccountId) -> Result<()> {
    let held = format!("{LIMITED} AND data ->> '$.accountId' = ?1");
    for thread in tx.rows::<Thread>(&held, [account])? {
        note(tx, thread.id, Trouble::forget_limit)?;
        go_on_now(tx, thread.id)?;
    }
    Ok(())
}

/// It no longer waits for a reset. Whether there is room is looked at again as it goes on.
fn go_on_now(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    tx.edit(thread, |thread: &mut Thread| {
        if let Some(retry) = &mut thread.retry {
            retry.resets_at = None;
        }
    })?;
    defer(tx, thread, tx.now)
}

/// The reset that a conversation waits for, if its provider gave one that is still to come.
fn awaited(thread: &Thread, now: Time) -> Option<Time> {
    thread.retry.as_ref().filter(|retry| retry.attempt == 1)?.resets_at.filter(|at| *at > now)
}

/// The reset still to come that a conversation is about to go on before.
fn early(thread: &Thread, trouble: &Trouble, now: Time) -> Option<Time> {
    let is_early = thread.retry.as_ref().is_some_and(|retry| retry.resets_at.is_none());
    trouble.ahead.reset.filter(|at| is_early && *at > now)
}

/// The account that pays for a conversation, or else the gateway. Nobody does without the provider.
fn payer(tx: &Tx, thread: &Thread) -> Option<Option<AccountId>> {
    let is_pooled = room::is_pooled(tx, tx.app, thread).ok()?;
    Some((!is_pooled).then_some(thread.account_id))
}

/// A conversation waits from here on: what is known says something already, and its plan is read until it is back.
pub fn watch(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    see(tx, thread);
    let thread = tx.get::<Thread>(thread)?;
    match payer(tx, &thread).filter(|_| awaited(&thread, tx.now).is_some()) {
        Some(payer) => timers::set_first(tx, &Timer::Plans(payer), tx.now),
        None => Ok(()),
    }
}

/// The last core may have read no plan for those who wait.
pub fn recover(tx: &mut Tx) -> Result<()> {
    tx.rows::<Thread>(LIMITED, [])?.into_iter().try_for_each(|thread| watch(tx, thread.id))
}

/// A whole reading was kept: of an account, or of those of the gateway. Whoever waits for a plan that was used up, and
/// that has room now, goes on before its time.
pub fn reviewed(tx: &mut Tx, account: Option<AccountId>) -> Result<()> {
    for thread in tx.rows::<Thread>(LIMITED, [])? {
        if payer(tx, &thread).is_some_and(|payer| payer == account) {
            see(tx, thread.id);
        }
    }
    Ok(())
}

/// Whether it would be dropped rather than go on now, as it may not be once its reset comes.
fn is_held_back(tx: &Tx, thread: ThreadId) -> Result<bool> {
    Ok(team::is_let_be(tx, thread)? || mochis::is_held(tx, thread)?)
}

/// What the last reading says to a conversation that waits for a reset. An error costs nobody the reading, nor a turn
/// its end.
fn see(tx: &mut Tx, thread: ThreadId) {
    heed(tx, thread).unwrap_or_else(|error| log!("conversation {thread} after its limit: {error:?}"));
}

fn heed(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let thread = tx.get::<Thread>(thread)?;
    let Some(reset) = awaited(&thread, tx.now) else { return Ok(()) };
    let ahead = Trouble::of(tx, thread.id)?.ahead;
    match (room::known(tx, tx.app, &thread)?, &ahead.spent) {
        (Room::Spent(_), _) => {
            let spent = Some(room::spent(tx, tx.app, &thread)?);
            if spent != ahead.spent {
                note(tx, thread.id, |trouble| trouble.ahead.spent = spent)?;
            }
        }
        (Room::Open, Some(spent)) if room::tells_of(tx, tx.app, &thread, spent)? => {
            let counts = ahead.until.is_some_and(|until| until > tx.now);
            let tries = if counts { ahead.tries } else { 0 };
            if tries < EARLY && !is_held_back(tx, thread.id)? {
                let until = ahead.until.max(Some(reset));
                // Another try takes a reading that shows it used up again.
                let ahead = Ahead { spent: None, tries: tries + 1, until, reset: Some(reset) };
                note(tx, thread.id, |trouble| trouble.ahead = ahead)?;
                go_on_now(tx, thread.id)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// Reads the plan of an account, or else of the gateway, for as long as some conversation waits for it. No provider
/// counts that as use.
pub fn look_again(tx: &mut Tx, payer: Option<AccountId>) -> Result<()> {
    let mut waiting = tx.rows::<Thread>(LIMITED, [])?.into_iter();
    let one = waiting.find(|thread| awaited(thread, tx.now).is_some() && self::payer(tx, thread) == Some(payer));
    let Some(thread) = one else { return Ok(()) };
    tx.then(move |app| {
        host::task::spawn(async move {
            if let Err(error) = room::ask(app, &thread, Haste::Look).await {
                log!("limits of the conversation {}: {error:?}", thread.id);
            }
        });
    });
    timers::set(tx, &Timer::Plans(payer), tx.now + LOOK)
}

/// Whoever pays for a conversation is asked, then the conversation goes on, waits, or stays with its person.
async fn look(app: &'static App, thread: Thread) {
    let room = room::ask(app, &thread, Haste::Now).await.unwrap_or_else(|error| {
        log!("limits of the conversation {}: {error:?}", thread.id);
        Room::Unknown
    });
    if let Err(error) = app.write(|tx| settle(tx, &thread, room)) {
        log!("conversation {} after its limit: {error:?}", thread.id);
    }
}

/// There is room again. A subagent of another machine goes on if its parent still wants it to, which is asked now.
pub fn back(tx: &mut Tx, thread: &Thread, turn: &Turn) -> Result<()> {
    if far::guest(tx, thread.id)?.is_none() {
        return go_on(tx, thread, turn);
    }
    // Asked again then, if the core stops before the answer or that machine is away.
    timers::set(tx, &Timer::Retry(thread.id), tx.now + ASKED)?;
    let (thread, turn) = (thread.id, turn.id);
    tx.then(move |app| {
        host::task::spawn(async move {
            let is_wanted = far::here::is_wanted(app, thread).await;
            if let Err(error) = app.write(|tx| heard(tx, thread, turn, is_wanted)) {
                log!("subagent {thread} after its limit: {error:?}");
            }
        });
    });
    Ok(())
}

/// What the parent says. `None` is a machine that did not answer: it may be off for the night, and is asked again.
fn heard(tx: &mut Tx, thread: ThreadId, turn: TurnId, is_wanted: Option<bool>) -> Result<()> {
    let Some(thread) = tx.find::<Thread>(thread)? else { return Ok(()) };
    // It was stopped, or somebody went on with it.
    if thread.retry.as_ref().is_none_or(|retry| retry.turn_id != turn) {
        return Ok(());
    }
    let turn = tx.get::<Turn>(turn)?;
    match is_wanted {
        Some(true) => go_on(tx, &thread, &turn),
        Some(false) => match early(&thread, &Trouble::of(tx, thread.id)?, tx.now) {
            // Its parent may want it to once the reset comes.
            Some(reset) => wait_again(tx, &turn, Some(reset)),
            None => rest(tx, &thread, &turn, UNWANTED),
        },
        None => Ok(()),
    }
}

fn go_on(tx: &mut Tx, thread: &Thread, turn: &Turn) -> Result<()> {
    let is_chosen = Trouble::of(tx, thread.id)?.first == First::Room;
    if !is_chosen && defer_for_pace(tx, thread.id)? {
        return Ok(());
    }
    let resets_at = thread.retry.as_ref().and_then(|retry| retry.resets_at);
    if !is_chosen {
        Pace { last: Some(tx.now), thread: Some(thread.id) }.put(tx, "all")?;
        note(tx, thread.id, |trouble| trouble.reset = resets_at)?;
    }
    give_up(tx, thread.id)?;
    let (lead, label) = if is_chosen {
        (after_a_limit(), "Resumed with the selected account or model")
    } else {
        let lead = "The subscription limit reset. Continue the current task from where it stopped.";
        (lead.into(), "Resumed after the usage limit reset")
    };
    take_up(tx, thread, turn, &lead, label).map(drop)
}

/// It stays with its person, who reads why.
pub fn rest(tx: &mut Tx, thread: &Thread, turn: &Turn, why: &str) -> Result<()> {
    tx.edit(thread.id, |thread: &mut Thread| {
        if let Some(recovery) = &mut thread.recovery {
            recovery.detail = Some(why.into());
        }
    })?;
    stay(tx, turn.id)
}

/// Whether a plan that should be back is not, or nobody knows yet.
pub fn still_waits(tx: &mut Tx, thread: &Thread, turn: &Turn) -> Result<bool> {
    let trouble = Trouble::of(tx, thread.id)?;
    if trouble.first != First::Nothing {
        // The core can stop before the answer.
        timers::set(tx, &Timer::Retry(thread.id), tx.now + ASKED)?;
        let thread = thread.clone();
        tx.then(move |app| drop(host::task::spawn(look(app, thread))));
        return Ok(true);
    }
    // Another window of the same plan can last longer.
    let reset = match (room::known(tx, tx.app, thread)?, early(thread, &trouble, tx.now)) {
        (Room::Spent(Some(reset)), _) => reset,
        (Room::Open, Some(_)) if !is_held_back(tx, thread.id)? => return Ok(false),
        // It cannot go on before its time any more.
        (_, Some(reset)) => reset,
        (_, None) => return Ok(false),
    };
    wait_again(tx, turn, Some(reset))?;
    Ok(true)
}

fn settle(tx: &mut Tx, asked: &Thread, room: Room) -> Result<()> {
    let Some(thread) = tx.find::<Thread>(asked.id)? else { return Ok(()) };
    let retry = thread.retry.as_ref().filter(|retry| retry.kind == RetryKind::UsageLimit);
    // Somebody went on, gave up, or chose again meanwhile.
    let Some(retry) = retry.filter(|_| thread.selection_version == asked.selection_version) else { return Ok(()) };
    let first = Trouble::of(tx, thread.id)?.first;
    let turn = tx.get::<Turn>(retry.turn_id)?;
    match (room, first) {
        (_, First::Nothing) => Ok(()),
        (Room::Open, First::Room) => back(tx, &thread, &turn),
        (Room::Spent(Some(reset)), _) => wait_again(tx, &turn, Some(reset)),
        (_, First::Room) => rest(tx, &thread, &turn, NO_QUOTA),
        (_, First::Reset) => wait_again(tx, &turn, room::first_back(tx, tx.app, &thread)?),
    }
}

/// The settings no longer let a conversation go on by itself after a limit.
pub fn forget_limits(tx: &mut Tx) -> Result<()> {
    for thread in tx.rows::<Thread>(LIMITED, [])? {
        if let Some(retry) = &thread.retry {
            stay(tx, retry.turn_id)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = 60_000;

    #[test]
    fn same_window_retries_back_off_then_stop() {
        let reset = Time(10 * MIN);
        // Initial wait: 60s after the reset, fresh count.
        let first = decide(Time(0), None, 0, Some(reset)).unwrap();
        assert_eq!(first, Next { at: Time(11 * MIN), resets_at: reset, attempt: 1, reset: None, tries: 0 });

        // After resuming at 11m, the provider still refuses: once with the past reset, once with a slightly shifted
        // reset within SAME_RESET, once with no reset at all, and then gives up on the fourth refusal.
        let mut clock = first.at;
        let mut before = Some(first.resets_at);
        let mut tries = first.tries;
        for (attempt, delay, reported) in
            [(2, 2 * MIN, Some(reset)), (3, 5 * MIN, Some(Time(reset.0 + 30_000))), (4, 15 * MIN, None)]
        {
            let next = decide(clock, before, tries, reported).expect("bounded retry");
            assert_eq!(next.at, Time(clock.0 + delay));
            assert_eq!((next.attempt, next.resets_at), (attempt, reset));
            clock = next.at;
            before = next.reset;
            tries = next.tries;
        }
        assert_eq!(decide(clock, before, tries, Some(reset)), None);
        assert_eq!(decide(clock, before, tries, None), None);
    }

    /// Each refusal says how long to wait from then on, so its reset is never the one before.
    #[test]
    fn a_short_wait_that_is_said_again_and_again_stops_too() {
        for wait in [30_000, 90_000, SAME_RESET as i64] {
            let (mut clock, mut before, mut tries) = (Time(0), None, 0);
            let mut attempts = vec![];
            while let Some(next) = decide(clock, before, tries, Some(Time(clock.0 + wait))) {
                attempts.push(next.attempt);
                assert!(attempts.len() <= TRIES, "{wait}: {attempts:?}");
                // It goes on then, and what it waited for is what it is asked about from there.
                (clock, before, tries) = (next.at, Some(next.resets_at), next.tries);
            }
            assert_eq!(attempts, [1, 2, 3, 4], "{wait}");
        }
    }

    #[test]
    fn a_later_reset_replaces_same_window_retries() {
        let first_reset = Time(10 * MIN);
        let later_reset = Time(120 * MIN);
        let next = decide(Time(13 * MIN), Some(first_reset), 2, Some(later_reset)).unwrap();
        assert_eq!(next, Next { at: Time(121 * MIN), resets_at: later_reset, attempt: 1, reset: None, tries: 0 });
    }

    #[test]
    fn a_past_or_missing_reset_without_a_prior_window_plans_nothing() {
        assert_eq!(decide(Time(10 * MIN), None, 0, Some(Time(9 * MIN))), None);
        assert_eq!(decide(Time(10 * MIN), None, 0, None), None);
    }

    #[test]
    fn many_threads_for_one_reset_do_not_wake_on_the_same_second() {
        let base = Time(11 * MIN);
        let mut planned = Vec::new();
        for offset in [0, 0, 200, -500, 100] {
            let at = spread_from(&mut planned.clone(), Time(base.0 + offset));
            planned.push(at.0);
        }
        assert_eq!(
            planned,
            [base.0, base.0 + STAGGER, base.0 + 2 * STAGGER, base.0 + 3 * STAGGER, base.0 + 4 * STAGGER]
        );
        // A distant thread is left where it is.
        let far = Time(20 * MIN);
        assert_eq!(spread_from(&mut planned, far), far);
    }
}
