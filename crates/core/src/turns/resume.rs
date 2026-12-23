//! Going on after a failure: which ones the core tries again by itself, when, and what a person can do about it.
//!
//! The row of a conversation says what is planned (`retry`) and what can go on (`recovery`). How often it was tried is
//! a [`Trouble`], which only the core needs. A turn that begins leaves both behind.

use super::{
    add,
    alone::{labelled, read_letters},
    check,
    ends::{self, Again, End, can_resume},
    last, limited, made, new_turn, opening, pump, remember, run, say, tell,
};
use crate::{
    error::{Result, log, refuse},
    goals, messages,
    store::{Document, Tx},
    team,
    timers::{self, Timer},
};
use agents::{Command, Failure, Outcome, Prompt};
use api::{
    Cancelled, ThreadId, Time, TurnId,
    messages::{Part, Role, Text},
    threads::{Phase, Thread, ThreadParams, ThreadStatus},
    turns::{Held, Operation, RecoverParams, Recovery, RecoveryKind, ResumeParams, Retry, RetryKind, Turn, TurnStatus},
};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// How long to leave a provider that has no room, one try after the other.
const NO_ROOM: [Duration; 3] = [Duration::from_secs(30), Duration::from_secs(120), Duration::from_secs(300)];
/// The same for an agent that went away.
const CUT: [Duration; 2] = [Duration::from_secs(3), Duration::from_secs(300)];

/// The same for one that did not even start.
const START: [Duration; 2] = [Duration::from_millis(500), Duration::from_secs(1)];

const CARRY_ON: &str = "Continue the current task from where it stopped. Verify interrupted work and give your final \
                        answer if finished.";

pub fn after_a_limit() -> String {
    format!("A usage limit interrupted the previous turn. {CARRY_ON}")
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Trouble {
    /// How often its turn found no room, and in what words.
    refused: usize,
    refusal: String,
    /// How often its agent went away, and how often it did before it said a word.
    cut: usize,
    unborn: usize,
    /// Its agent had lost the conversation, and another was told it.
    told_again: bool,
    /// The last reset it went on after. A plan that is still used up then is not waited for again.
    pub reset: Option<Time>,
    pub first: First,
}

/// What has to be known before a conversation goes on after a limit.
#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum First {
    #[default]
    Nothing,
    /// When its plan is back: its agent did not say.
    Reset,
    /// Whether what a person chose instead has room.
    Room,
}

impl Document for Trouble {
    const NAME: &'static str = "trouble";
    type Id = ThreadId;
}

pub fn note(tx: &mut Tx, thread: ThreadId, change: impl FnOnce(&mut Trouble)) -> Result<Trouble> {
    let mut trouble = Trouble::of(tx, thread)?;
    change(&mut trouble);
    trouble.put(tx, thread)?;
    Ok(trouble)
}

/// It went well: whatever goes wrong next is counted from the start.
pub fn forget(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    Trouble::forget(tx, thread)
}

/// A turn begins, so nothing is planned for the one before.
pub fn begun(tx: &mut Tx, turn: &Turn) -> Result<()> {
    if turn.execution.operation != Some(Operation::Resume) {
        forget(tx, turn.thread_id)?;
    }
    tx.edit(turn.thread_id, |thread: &mut Thread| (thread.retry, thread.recovery) = (None, None)).map(drop)
}

pub fn plan(tx: &mut Tx, turn: &Turn, retry: Retry) -> Result<()> {
    timers::set(tx, &Timer::Retry(turn.thread_id), retry.at)?;
    tx.edit(turn.thread_id, |thread: &mut Thread| thread.retry = Some(retry)).map(drop)
}

/// Nothing is planned any more.
pub fn give_up(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    tx.edit(thread, |thread: &mut Thread| thread.retry = None).map(drop)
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

/// The agent could not start, for a reason that goes away by itself: the turn starts another, unless it did often enough
/// or a person stopped it.
pub fn start_again(tx: &mut Tx, turn: TurnId) -> Result<bool> {
    let turn = tx.get::<Turn>(turn)?;
    let is_stopped = r#"SELECT 1 FROM commands WHERE thread = ?1 AND data = '"Interrupt"'"#;
    if tx.one::<i64>(is_stopped, [turn.thread_id])?.is_some() {
        return Ok(false);
    }
    let attempt = note(tx, turn.thread_id, |trouble| trouble.unborn += 1)?.unborn;
    let Some(delay) = START.get(attempt - 1) else { return Ok(false) };
    let (kind, at, attempts) = (RetryKind::Capacity, tx.now + *delay, START.len());
    plan(tx, &turn, Retry { kind, turn_id: turn.id, at, attempt, attempts, resets_at: None })?;
    Ok(true)
}

/// The agent no longer has the conversation: another is told what was said in it, and goes on with the turn. It is done
/// once, for an agent that loses that one too would do so for ever.
pub fn tell_again(tx: &mut Tx, turn: &Turn) -> Result<bool> {
    let thread = turn.thread_id;
    log!("{thread}: its agent no longer has the conversation");
    let was_told = Trouble::of(tx, thread)?.told_again;
    note(tx, thread, |trouble| trouble.told_again = true)?;
    lose_session(tx, thread)?;
    if was_told || !can_resume(turn) {
        return Ok(false);
    }
    open_again(tx, turn)?;
    Ok(true)
}

/// Tells another agent what the turn is for, with what was added since: that was maybe told to the one that is gone.
fn open_again(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let thread = turn.thread_id;
    tx.execute("DELETE FROM commands WHERE thread = ?1", [thread])?;
    let command = opening(tx, turn)?;
    tell(tx, thread, &command)?;
    messages::added(tx, turn.id)?.into_iter().try_for_each(|message| add(tx, thread, message))
}

/// No agent has the conversation any more: the next one is told what was said.
pub fn lose_session(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    tx.edit(thread, forget_session).map(drop)
}

pub fn forget_session(thread: &mut Thread) {
    (thread.session_id, thread.session_resume_at, thread.context) = (None, None, None);
    thread.session_generation += 1;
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
    if retry.kind == RetryKind::UsageLimit && limited::still_waits(tx, &thread, &turn)? {
        return Ok(());
    }
    give_up(tx, thread.id)?;
    let (lead, label) = match retry.kind {
        RetryKind::Capacity => {
            run::progress(tx, thread.id, turn.id, Phase::Starting, None, tx.now);
            let answered = messages::answered(tx, turn.id)?;
            if !answered && tx.one::<i64>("SELECT 1 FROM runs WHERE id = ?1", [thread.id])?.is_none() {
                return open_again(tx, &turn);
            }
            let command = if answered {
                let text = "Model capacity interrupted the last attempt. Continue from where you stopped.".into();
                Command::Prompt(Prompt { text, ..Prompt::default() })
            } else {
                opening(tx, &turn)?
            };
            return tell(tx, thread.id, &command);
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
    let activity = messages::activity_of(tx, cut.id)?;
    let mut parts = vec![Part::Text(Text { activity, ..labelled(lead.into(), label) })];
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
    check(tx, &thread, asked.expected_selection_version)?;
    let cut = last(tx, thread.id)?.filter(|turn| turn.id == asked.turn_id && turn.status == TurnStatus::Error);
    let Some(cut) = cut.filter(can_resume) else {
        refuse!(
            { "field": "turnId", "threadId": thread.id, "turnId": asked.turn_id },
            "Only the last turn of a conversation can go on, once it was interrupted."
        );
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
    let lead = if limited { after_a_limit() } else { CARRY_ON.into() };
    take_up(tx, &thread, &cut, &lead, "Resumed interrupted work")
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
    give_up(tx, thread_id)?;
    if retry.kind != RetryKind::Capacity {
        let turn = tx.get(retry.turn_id)?;
        team::ended(tx, &turn)?;
        read_letters(tx, thread_id)?;
        pump(tx, thread_id)?;
    } else {
        let message = Trouble::of(tx, thread_id)?.refusal;
        ends::end(tx, retry.turn_id, End::Said(Outcome::Failed { why: Failure::Other, message }), None)?;
    }
    goals::stopped(tx, thread_id)?;
    Ok(Cancelled { cancelled: true })
}
