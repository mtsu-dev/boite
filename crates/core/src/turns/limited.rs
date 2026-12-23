//! What becomes of a conversation whose plan is used up: it goes on once the plan is back, if the settings say so, or
//! once a person chose something that has room.

use super::{
    ends::can_resume,
    pump,
    resume::{First, Trouble, after_a_limit, give_up, note, plan, take_up},
};
use crate::{
    App,
    error::{Result, log},
    goals,
    limits::room::{self, Room},
    settings::settings,
    store::{Document, Tx},
    timers::{self, Timer},
};
use api::{
    AccountId, Time,
    threads::Thread,
    turns::{Recovery, RecoveryKind, Retry, RetryKind, Turn},
};
use std::time::Duration;

/// A plan is back a little after its provider says so.
const MARGIN: Duration = Duration::from_secs(60);
/// Two resets this close are the same one, in milliseconds.
const SAME_RESET: u64 = 120_000;
/// How long whoever pays has to say how things stand, before it is asked again.
const ASKED: Duration = Duration::from_secs(60);
const NO_QUOTA: &str = "The selected account or model has no confirmed quota left.";

/// The plan is used up until `resets_at`: the conversation can go on then, by itself if the settings say so.
pub fn after_limit(tx: &mut Tx, turn: &Turn, resets_at: Option<Time>) -> Result<()> {
    if !can_resume(turn) {
        return Ok(());
    }
    // An agent can still know of one that has passed.
    let resets_at = resets_at.filter(|reset| *reset > tx.now);
    let recovery =
        Recovery { turn_id: turn.id, kind: RecoveryKind::UsageLimit, resets_at: Some(resets_at), detail: None };
    tx.edit(turn.thread_id, |thread: &mut Thread| thread.recovery = Some(recovery))?;
    if !settings(tx)?.auto_resume_limited_threads {
        return Ok(());
    }
    match resets_at {
        Some(reset) => wait_for(tx, turn, reset),
        None => ask(tx, turn, First::Reset),
    }
}

/// Goes on once the plan is back. A plan that was already waited for is not.
fn wait_for(tx: &mut Tx, turn: &Turn, reset: Time) -> Result<()> {
    let trouble = note(tx, turn.thread_id, |trouble| trouble.first = First::Nothing)?;
    if trouble.reset.is_some_and(|before| before.0.abs_diff(reset.0) <= SAME_RESET) {
        return give_up(tx, turn.thread_id);
    }
    tx.edit(turn.thread_id, |thread: &mut Thread| {
        if let Some(recovery) = &mut thread.recovery {
            (recovery.resets_at, recovery.detail) = (Some(Some(reset)), None);
        }
    })?;
    let (kind, resets_at) = (RetryKind::UsageLimit, Some(reset));
    plan(tx, turn, Retry { kind, turn_id: turn.id, at: reset + MARGIN, attempt: 1, attempts: 1, resets_at })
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
    if !settings(tx)?.auto_resume_limited_threads {
        return Ok(());
    }
    let turn = tx.get::<Turn>(held.turn_id)?;
    note(tx, thread.id, |trouble| trouble.reset = None)?;
    ask(tx, &turn, First::Room)
}

/// The plan of an account is back before its time.
pub fn freed(tx: &mut Tx, account: AccountId) -> Result<()> {
    let held = "WHERE data ->> '$.retry.kind' = 'usage-limit' AND data ->> '$.accountId' = ?1";
    for thread in tx.rows::<Thread>(held, [account])? {
        timers::set(tx, &Timer::Retry(thread.id), tx.now)?;
    }
    Ok(())
}

/// Whoever pays for a conversation is asked, then the conversation goes on, waits, or stays with its person.
async fn look(app: &'static App, thread: Thread) {
    let room = room::ask(app, &thread).await.unwrap_or_else(|error| {
        log!("limits of the conversation {}: {error:?}", thread.id);
        Room::Unknown
    });
    if let Err(error) = app.write(|tx| settle(tx, &thread, room)) {
        log!("conversation {} after its limit: {error:?}", thread.id);
    }
}

/// Whether a plan that should be back is not, or nobody knows yet.
pub fn still_waits(tx: &mut Tx, thread: &Thread, turn: &Turn) -> Result<bool> {
    if Trouble::of(tx, thread.id)?.first != First::Nothing {
        // The core can stop before the answer.
        timers::set(tx, &Timer::Retry(thread.id), tx.now + ASKED)?;
        let thread = thread.clone();
        tx.then(move |app| drop(tokio::spawn(look(app, thread))));
        return Ok(true);
    }
    // Another window of the same plan can last longer.
    let Room::Spent(Some(reset)) = room::known(tx, tx.app, thread)? else { return Ok(false) };
    wait_for(tx, turn, reset)?;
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
        (Room::Open, First::Room) => {
            take_up(tx, &thread, &turn, &after_a_limit(), "Resumed with the selected account or model").map(drop)
        }
        (Room::Spent(Some(reset)), _) => wait_for(tx, &turn, reset),
        (Room::Open | Room::Spent(None) | Room::Unknown, _) => tx
            .edit(thread.id, |thread: &mut Thread| {
                thread.retry = None;
                if let Some(recovery) = thread.recovery.as_mut().filter(|_| first == First::Room) {
                    recovery.detail = Some(NO_QUOTA.into());
                }
            })
            .map(drop),
    }
}

/// The settings no longer let a conversation go on by itself after a limit.
pub fn forget_limits(tx: &mut Tx) -> Result<()> {
    for thread in tx.rows::<Thread>("WHERE data ->> '$.retry.kind' = 'usage-limit'", [])? {
        give_up(tx, thread.id)?;
        pump(tx, thread.id)?;
        goals::stopped(tx, thread.id)?;
    }
    Ok(())
}
