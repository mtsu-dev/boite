//! Going on after a failure: which ones the core tries again by itself, when, and what a person can do about it.
//!
//! The row of a conversation says what is planned (`retry`) and what can go on (`recovery`). How often it was tried is
//! a [`Trouble`], which only the core needs. A turn that begins leaves both behind.

use super::{
    add,
    alone::read_letters,
    ends::{self, Again, End, can_resume},
    made, new_turn, opening, pump, remember, run, say,
};
use crate::{
    App,
    error::{Result, log, refuse},
    goals,
    limits::room::{self, Room},
    messages,
    settings::settings,
    store::{Db, Tx},
    team,
    timers::{self, Timer},
};
use agents::{Command, Failure, Outcome, Prompt};
use api::{
    AccountId, ThreadId, Time, TurnId,
    messages::{Part, Role, Text},
    threads::{Phase, Thread, ThreadParams, ThreadStatus},
    turns::{
        Cancelled, Held, Operation, RecoverParams, Recovery, RecoveryKind, ResumeParams, Retry, RetryKind, Turn,
        TurnStatus,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::Duration;

/// How long to leave a provider that has no room, one try after the other.
const NO_ROOM: [Duration; 3] = [Duration::from_secs(30), Duration::from_secs(120), Duration::from_secs(300)];
/// The same for an agent that went away.
const CUT: [Duration; 2] = [Duration::from_secs(3), Duration::from_secs(300)];
/// A plan is back a little after its provider says so.
const MARGIN: Duration = Duration::from_secs(60);
/// Two resets this close are the same one, in milliseconds.
const SAME_RESET: u64 = 120_000;

/// How long whoever pays has to say how things stand, before it is asked again.
const ASKED: Duration = Duration::from_secs(60);
const NO_QUOTA: &str = "The selected account or model has no confirmed quota left.";

const CARRY_ON: &str = "Continue the current task from where it stopped. Verify interrupted work and give your final \
                        answer if finished.";

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Trouble {
    /// How often its turn found no room, and in what words.
    refused: usize,
    refusal: String,
    /// How often its agent went away.
    cut: usize,
    /// Its agent had lost the conversation, and another was told it.
    told_again: bool,
    /// The last reset it went on after. A plan that is still used up then is not waited for again.
    reset: Option<Time>,
    first: First,
}

/// What has to be known before a conversation goes on after a limit.
#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
enum First {
    #[default]
    Nothing,
    /// When its plan is back: its agent did not say.
    Reset,
    /// Whether what a person chose instead has room.
    Room,
}

fn document(thread: ThreadId) -> String {
    format!("trouble/{thread}")
}

fn note(tx: &mut Tx, thread: ThreadId, change: impl FnOnce(&mut Trouble)) -> Result<Trouble> {
    let mut trouble = tx.document::<Trouble>(&document(thread))?;
    change(&mut trouble);
    tx.put_document(&document(thread), &trouble)?;
    Ok(trouble)
}

/// It went well: whatever goes wrong next is counted from the start.
pub fn forget(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    tx.execute("DELETE FROM documents WHERE id = ?1", [document(thread)]).map(drop)
}

/// A turn begins, so nothing is planned for the one before.
pub fn begun(tx: &mut Tx, turn: &Turn) -> Result<()> {
    if turn.execution.operation != Some(Operation::Resume) {
        forget(tx, turn.thread_id)?;
    }
    tx.edit(turn.thread_id, |thread: &mut Thread| (thread.retry, thread.recovery) = (None, None)).map(drop)
}

fn plan(tx: &mut Tx, turn: &Turn, retry: Retry) -> Result<()> {
    timers::set(tx, &Timer::Retry(turn.thread_id), retry.at)?;
    tx.edit(turn.thread_id, |thread: &mut Thread| thread.retry = Some(retry)).map(drop)
}

/// The provider has no room: the turn waits, unless it did so often enough.
pub fn wait_for_room(tx: &mut Tx, turn: &Turn, refusal: &str) -> Result<bool> {
    let trouble = note(tx, turn.thread_id, |trouble| {
        trouble.refused += 1;
        trouble.refusal = refusal.into();
    })?;
    let Some(delay) = NO_ROOM.get(trouble.refused - 1) else { return Ok(false) };
    let (at, attempts) = (tx.now + *delay, NO_ROOM.len());
    let (kind, attempt) = (RetryKind::Capacity, trouble.refused);
    plan(tx, turn, Retry { kind, turn_id: turn.id, at, attempt, attempts, resets_at: None })?;
    run::progress(tx, turn.thread_id, turn.id, Phase::Retrying, Some(refusal.into()), tx.now);
    Ok(true)
}

/// The agent no longer has the conversation: another is told what was said in it, and goes on with the turn. It is done
/// once, for an agent that loses that one too would do so for ever.
pub fn tell_again(tx: &mut Tx, turn: &Turn) -> Result<bool> {
    let thread = turn.thread_id;
    log!("{thread}: its agent no longer has the conversation");
    let was_told = tx.document::<Trouble>(&document(thread))?.told_again;
    note(tx, thread, |trouble| trouble.told_again = true)?;
    lose_session(tx, thread)?;
    if was_told || !can_resume(turn) {
        return Ok(false);
    }
    // What was added since was maybe told to the one that is gone.
    tx.execute("DELETE FROM commands WHERE thread = ?1", [thread])?;
    let command = opening(tx, turn)?;
    super::tell(tx, thread, &command)?;
    messages::added(tx, turn.id)?.into_iter().try_for_each(|message| add(tx, thread, message))?;
    Ok(true)
}

/// No agent has the conversation any more: the next one is told what was said.
pub fn lose_session(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    tx.edit(thread, |thread: &mut Thread| {
        (thread.session_id, thread.session_resume_at, thread.context) = (None, None, None);
        thread.session_generation += 1;
    })
    .map(drop)
}

/// The plan is used up until `resets_at`: the conversation can go on then, by itself if the settings say so.
pub fn after_limit(tx: &mut Tx, turn: &Turn, resets_at: Option<Time>) -> Result<()> {
    if !can_resume(turn) {
        return Ok(());
    }
    let recovery = Recovery { turn_id: turn.id, kind: RecoveryKind::UsageLimit, resets_at, detail: None };
    tx.edit(turn.thread_id, |thread: &mut Thread| thread.recovery = Some(recovery))?;
    if !settings(tx)?.auto_resume_limited_threads {
        return Ok(());
    }
    match resets_at.filter(|reset| *reset > tx.now) {
        Some(reset) => wait_for(tx, turn, reset),
        None => ask(tx, turn, First::Reset),
    }
}

/// Goes on once the plan is back. A plan that was already waited for is not.
fn wait_for(tx: &mut Tx, turn: &Turn, reset: Time) -> Result<()> {
    let trouble = note(tx, turn.thread_id, |trouble| trouble.first = First::Nothing)?;
    if trouble.reset.is_some_and(|before| before.0.abs_diff(reset.0) <= SAME_RESET) {
        return tx.edit(turn.thread_id, |thread: &mut Thread| thread.retry = None).map(drop);
    }
    tx.edit(turn.thread_id, |thread: &mut Thread| {
        if let Some(recovery) = &mut thread.recovery {
            (recovery.resets_at, recovery.detail) = (Some(reset), None);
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

fn settle(tx: &mut Tx, asked: &Thread, room: Room) -> Result<()> {
    let Some(thread) = tx.find::<Thread>(asked.id)? else { return Ok(()) };
    let retry = thread.retry.as_ref().filter(|retry| retry.kind == RetryKind::UsageLimit);
    // Somebody went on, gave up, or chose again meanwhile.
    let Some(retry) = retry.filter(|_| thread.selection_version == asked.selection_version) else { return Ok(()) };
    let first = tx.document::<Trouble>(&document(thread.id))?.first;
    let turn = tx.get::<Turn>(retry.turn_id)?;
    match (room, first) {
        (_, First::Nothing) => Ok(()),
        (Room::Open, First::Room) => {
            let lead = format!("A usage limit interrupted the previous turn. {CARRY_ON}");
            take_up(tx, &thread, &turn, &lead, "Resumed with the selected account or model").map(drop)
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

/// The turn was cut short: a person can go on with it, and it goes on alone after an accident.
pub fn after_cut(tx: &mut Tx, turn: &Turn, again: Again) -> Result<()> {
    if !can_resume(turn) {
        return Ok(());
    }
    let recovery = Recovery { turn_id: turn.id, kind: RecoveryKind::Interrupted, resets_at: None, detail: None };
    tx.edit(turn.thread_id, |thread: &mut Thread| (thread.retry, thread.recovery) = (None, Some(recovery)))?;
    if again == Again::IfAsked {
        return Ok(());
    }
    let attempt = note(tx, turn.thread_id, |trouble| trouble.cut += 1)?.cut;
    let Some(delay) = CUT.get(attempt - 1) else { return Ok(()) };
    let (kind, at) = (RetryKind::AutoContinue, tx.now + *delay);
    plan(tx, turn, Retry { kind, turn_id: turn.id, at, attempt, attempts: CUT.len(), resets_at: None })
}

/// The moment came to try again.
pub fn due(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let Some(thread) = tx.find::<Thread>(thread)? else { return Ok(()) };
    let Some(retry) = thread.retry.clone() else { return Ok(()) };
    let turn = tx.get::<Turn>(retry.turn_id)?;
    if retry.kind == RetryKind::UsageLimit {
        if tx.document::<Trouble>(&document(thread.id))?.first != First::Nothing {
            // The core can stop before the answer.
            timers::set(tx, &Timer::Retry(thread.id), tx.now + ASKED)?;
            tx.then(move |app| drop(tokio::spawn(look(app, thread))));
            return Ok(());
        }
        // Another window of the same plan can last longer.
        if let Room::Spent(Some(reset)) = room::known(tx, tx.app, &thread)? {
            return wait_for(tx, &turn, reset);
        }
    }
    tx.edit(thread.id, |thread: &mut Thread| thread.retry = None)?;
    let (lead, label) = match retry.kind {
        RetryKind::Capacity => {
            run::progress(tx, thread.id, turn.id, Phase::Starting, None, tx.now);
            let command = if messages::answered(tx, turn.id)? {
                let text = "Model capacity interrupted the last attempt. Continue from where you stopped.".into();
                Command::Prompt(Prompt { text, ..Prompt::default() })
            } else {
                opening(tx, &turn)?
            };
            return super::tell(tx, thread.id, &command);
        }
        RetryKind::UsageLimit => {
            note(tx, thread.id, |trouble| trouble.reset = retry.resets_at)?;
            (
                "The subscription limit reset. Continue the current task from where it stopped.",
                "Resumed after the usage limit reset",
            )
        }
        RetryKind::AutoContinue => (
            "Boite stopped unexpectedly and restarted. Verify interrupted commands and resume where you stopped.",
            "Resumed after a crash",
        ),
    };
    take_up(tx, &thread, &turn, lead, label).map(drop)
}

/// Another turn takes up the work of one that was cut.
pub fn take_up(tx: &mut Tx, thread: &Thread, cut: &Turn, lead: &str, label: &str) -> Result<Turn> {
    let key = format!("resume/{}", cut.id);
    if let Some(turn) = made::<TurnId>(tx, Some(&key))? {
        return tx.get(turn);
    }
    let turn = new_turn(thread, tx.now, Some(Operation::Resume));
    let more = [("displayText".to_string(), json!(label))].into_iter().collect();
    let activity = messages::activity_of(tx, cut.id)?;
    let mut parts = vec![Part::Text(Text { text: lead.into(), activity, more, ..Text::default() })];
    // The agent of a turn that never answered may not have heard what it was for.
    if !messages::answered(tx, cut.id)? {
        let (text, attachments) = messages::prompt(tx, cut.id)?;
        let mut said = messages::sent(text, attachments).into_iter();
        if let (Some(Part::Text(lead)), Some(Part::Text(prompt))) = (parts.first_mut(), said.next()) {
            lead.text += &format!("\n\n{}", prompt.text);
        }
        parts.extend(said);
    }
    say(tx, &turn, Role::System, &parts)?;
    tx.put(&turn)?;
    remember(tx, Some(&key), turn.id)?;
    tx.edit(thread.id, |thread: &mut Thread| {
        (thread.retry, thread.recovery) = (None, None);
        if matches!(thread.status, ThreadStatus::Idle | ThreadStatus::Error) {
            thread.status = ThreadStatus::Queued;
        }
    })?;
    pump(tx, thread.id)?;
    tx.get(turn.id)
}

/// A person goes on with the last turn, whatever was planned for it.
pub fn resume(tx: &mut Tx, asked: ResumeParams) -> Result<Turn> {
    if let Some(turn) = made::<TurnId>(tx, Some(&format!("resume/{}", asked.turn_id)))? {
        return tx.get(turn);
    }
    let thread = tx.get::<Thread>(asked.thread_id)?;
    super::check(tx, &thread, asked.expected_selection_version)?;
    let cut = last(tx, thread.id)?.filter(|turn| turn.id == asked.turn_id && turn.status == TurnStatus::Error);
    let Some(cut) = cut.filter(can_resume) else {
        refuse!("Only the last turn of a conversation can go on, once it was interrupted.");
    };
    let limited = thread.recovery.as_ref().is_some_and(|recovery| recovery.kind == RecoveryKind::UsageLimit);
    let thread = if asked.model.is_some() || asked.effort.is_some() {
        if !limited {
            refuse!("The model and the effort can only change here after a usage limit.");
        }
        tx.edit(thread.id, |thread: &mut Thread| {
            thread.model = asked.model.unwrap_or(thread.model.take());
            thread.effort = asked.effort.unwrap_or(thread.effort.take());
            thread.selection_version += 1;
        })?
    } else {
        thread
    };
    let lead =
        if limited { format!("A usage limit interrupted the previous turn. {CARRY_ON}") } else { CARRY_ON.into() };
    take_up(tx, &thread, &cut, &lead, "Resumed interrupted work")
}

pub fn last(db: &Db, thread: ThreadId) -> Result<Option<Turn>> {
    Ok(db.rows("WHERE thread = ?1 ORDER BY queued DESC, rowid DESC LIMIT 1", [thread])?.pop())
}

/// A person says what becomes of a prompt that waited through a long absence.
pub fn recover(tx: &mut Tx, asked: RecoverParams) -> Result<Turn> {
    let turn = tx.get::<Turn>(asked.turn_id)?;
    if turn.thread_id != asked.thread_id || turn.queue_hold.is_none() {
        refuse!("This prompt no longer waits for you.");
    }
    match asked.action {
        Held::Resume => {
            tx.edit(turn.id, |turn: &mut Turn| turn.queue_hold = None)?;
            pump(tx, turn.thread_id)?;
        }
        Held::Discard => ends::end(tx, turn.id, End::Said(Outcome::Stopped), None)?,
    }
    tx.get(turn.id)
}

/// A person gives up what was planned.
pub fn cancel(tx: &mut Tx, ThreadParams { thread_id }: ThreadParams) -> Result<Cancelled> {
    let Some(retry) = tx.get::<Thread>(thread_id)?.retry else { return Ok(Cancelled { cancelled: false }) };
    tx.edit(thread_id, |thread: &mut Thread| thread.retry = None)?;
    if retry.kind != RetryKind::Capacity {
        let turn = tx.get(retry.turn_id)?;
        team::ended(tx, &turn)?;
        read_letters(tx, thread_id)?;
        pump(tx, thread_id)?;
    } else {
        let message = tx.document::<Trouble>(&document(thread_id))?.refusal;
        ends::end(tx, retry.turn_id, End::Said(Outcome::Failed { why: Failure::Other, message }), None)?;
    }
    goals::stopped(tx, thread_id)?;
    Ok(Cancelled { cancelled: true })
}

/// The settings no longer let a conversation go on by itself after a limit.
pub fn forget_limits(tx: &mut Tx) -> Result<()> {
    for thread in tx.rows::<Thread>("WHERE data ->> '$.retry.kind' = 'usage-limit'", [])? {
        tx.edit(thread.id, |thread: &mut Thread| thread.retry = None)?;
        pump(tx, thread.id)?;
        goals::stopped(tx, thread.id)?;
    }
    Ok(())
}
