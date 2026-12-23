//! Going on after a failure: which ones the core tries again by itself, when, and what a person can do about it.
//!
//! The row of a conversation says what is planned (`retry`) and what can go on (`recovery`). How often it was tried is
//! a [`Trouble`], which only the core needs. A turn that begins leaves both behind.

use super::{
    add,
    after::{Cause, go_on_after},
    alone::{labelled, read_letters},
    begin::can_run,
    check,
    ends::{self, Again, End, can_resume},
    last, left, limited, made, new_turn, opening, pump, remember, run, say, switched, tell,
};
use crate::{
    accounts, background,
    error::{Error, Result, log, refuse},
    goals, messages,
    mochis::{self, Source},
    providers::models,
    store::{Db, Document, Tx},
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
use serde_json::json;
use std::time::Duration;

/// How long to leave a provider that has no room, one try after the other.
const NO_ROOM: [Duration; 3] = [Duration::from_secs(30), Duration::from_secs(120), Duration::from_secs(300)];

/// The same for one that did not even start.
const START: [Duration; 2] = [Duration::from_millis(500), Duration::from_secs(1)];

pub const CARRY_ON: &str = "Continue the current task from where it stopped. Verify interrupted work and give your final \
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
    /// How often in a row it was cut, and by what the last time.
    pub cut: usize,
    pub cause: Option<Cause>,
    /// How often its agent went away before it said a word.
    unborn: usize,
    /// The turn that looks at what its agent had left running as it ended.
    pub review: Option<TurnId>,
    /// Its agent had lost the conversation, and another was told it.
    told_again: bool,
    /// The last reset it went on after. A plan that is still used up then is not waited for again.
    pub reset: Option<Time>,
    pub first: First,
    /// How often the machine of its parent did not answer whether it is to go on.
    pub unheard: usize,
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
    match turn.execution.operation {
        None => forget(tx, turn.thread_id)?,
        Some(Operation::Resume) => {}
        // It is not what a person wanted next.
        Some(_) => {
            let Trouble { cut, review, .. } = Trouble::of(tx, turn.thread_id)?;
            Trouble { cut, review, ..Trouble::default() }.put(tx, turn.thread_id)?;
        }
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
    if left::session(tx, &tx.get(thread)?, Some(turn))?.elsewhere {
        return Ok(false);
    }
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
    messages::added(tx, turn.id)?.into_iter().try_for_each(|message| add(tx, thread, message))?;
    if turn.switched.is_some() {
        // It was to go on where its account left, and is told all of it now.
        switched::say_again(tx, turn.id, None)?;
    }
    Ok(())
}

/// No agent has the conversation any more: the next one is told what was said.
pub fn lose_session(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    tx.edit(thread, forget_session).map(drop)
}

pub fn forget_session(thread: &mut Thread) {
    (thread.session_id, thread.session_resume_at) = (None, None);
    (thread.context, thread.prompt_cache) = (None, None);
    thread.session_generation += 1;
}

/// The turn was cut short: a person can go on with it, and it goes on alone after an accident.
pub fn after_cut(tx: &mut Tx, turn: &Turn, again: Again, why: &str) -> Result<()> {
    if !can_resume(turn) {
        return Ok(());
    }
    let recovery = Recovery { turn_id: turn.id, kind: RecoveryKind::Interrupted, resets_at: None, detail: None };
    tx.edit(turn.thread_id, |thread: &mut Thread| (thread.retry, thread.recovery) = (None, Some(recovery)))?;
    match again {
        Again::IfAsked => Ok(()),
        Again::AfterCrash => go_on_after(tx, turn, Cause::Crash),
        Again::AfterError => go_on_after(tx, turn, Cause::Error(why.trim().into())),
    }
}

/// The moment came to try again.
pub fn due(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let Some(thread) = tx.find::<Thread>(thread)? else { return Ok(()) };
    let Some(retry) = thread.retry.clone() else { return Ok(()) };
    let turn = tx.get::<Turn>(retry.turn_id)?;
    let is_limit = retry.kind == RetryKind::UsageLimit;
    if is_limit && limited::still_waits(tx, &thread, &turn)? {
        return Ok(());
    }
    if retry.kind != RetryKind::Capacity && mochis::holds(tx, thread.id, Source::Resume)? {
        give_up(tx, thread.id)?;
        return left(tx, &turn);
    }
    if is_limit {
        return limited::back(tx, &thread, &turn);
    }
    give_up(tx, thread.id)?;
    let (lead, label) = match retry.kind {
        RetryKind::Capacity => {
            if let Err(error) = can_run(tx, turn.id) {
                return ends::end(tx, turn.id, End::Cut { why: error.problem().message, again: Again::IfAsked }, None);
            }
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
        RetryKind::UsageLimit | RetryKind::AutoContinue => {
            let cause = Trouble::of(tx, thread.id)?.cause.unwrap_or(Cause::Crash);
            if matches!(cause, Cause::Work(..)) {
                // Its agent is told of it here.
                background::forget_loss(tx, thread.id)?;
            }
            cause.words()
        }
    };
    take_up(tx, &thread, &turn, &lead, label).map(drop)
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
    // The agent of a turn that never answered may not have heard what it was for. One that fails again is told anew.
    let again = cut.execution.operation == Some(Operation::Resume);
    if again || !messages::answered(tx, cut.id)? {
        let asked = if again { stated(tx, cut)? } else { cut.id };
        let (mut text, mut attachments) = messages::request(tx, asked)?;
        let mut added = messages::added(tx, asked)?;
        if asked != cut.id {
            added.extend(messages::added(tx, cut.id)?);
        }
        for message in added {
            let (more, files) = messages::said(tx, message)?;
            text += &format!("\n\n{more}");
            attachments.extend(files);
        }
        let mut said = messages::sent(text, attachments).into_iter();
        if let (Some(Part::Text(lead)), Some(Part::Text(prompt))) = (parts.first_mut(), said.next()) {
            lead.text += &format!("\n\n{}", prompt.text);
        }
        parts.extend(said);
    }
    say(tx, &turn, Role::System, &parts)?;
    tx.put(&turn)?;
    remember(tx, Some(&key), turn.id)?;
    mochis::taken_up(tx, cut.id, turn.id)?;
    tx.edit(thread.id, |thread: &mut Thread| {
        (thread.retry, thread.recovery) = (None, None);
        if matches!(thread.status, ThreadStatus::Idle | ThreadStatus::Error) {
            thread.status = ThreadStatus::Queued;
        }
    })?;
    pump(tx, thread.id)?;
    tx.get(turn.id)
}

/// The turn whose request a resumed one goes on with.
fn stated(db: &Db, resumed: &Turn) -> Result<TurnId> {
    let sql = "SELECT id FROM turns WHERE thread = ?1 AND queued <= ?2
        AND data ->> '$.execution.operation' IS NOT 'resume' ORDER BY queued DESC, rowid DESC LIMIT 1";
    Ok(db.one(sql, (resumed.thread_id, resumed.queued_at))?.unwrap_or(resumed.id))
}

/// A person goes on with the last turn, whatever was planned for it.
pub fn resume(tx: &mut Tx, asked: ResumeParams) -> Result<Turn> {
    if let Some(turn) = made::<TurnId>(tx, Some(&format!("resume/{}", asked.turn_id)))? {
        let turn = tx.get::<Turn>(turn)?;
        let ran = &turn.execution;
        if asked.model.as_ref().is_some_and(|model| *model != ran.model) {
            refuse!("this turn already resumed on another model");
        }
        if asked.effort.as_ref().is_some_and(|effort| *effort != ran.effort) {
            refuse!("this turn already resumed with another reasoning effort");
        }
        return Ok(turn);
    }
    let thread = tx.get::<Thread>(asked.thread_id)?;
    check(tx, &thread, asked.expected_selection_version)?;
    accounts::check_login(tx, thread.account_id)?;
    let cut = last(tx, thread.id)?.filter(|turn| turn.id == asked.turn_id && turn.status == TurnStatus::Error);
    let Some(cut) = cut.filter(can_resume) else {
        let data = json!({ "field": "turnId", "threadId": thread.id, "turnId": asked.turn_id });
        return Err(Error::Because("turnId must name the latest interrupted turn of this thread".into(), data));
    };
    let limited = thread.recovery.as_ref().is_some_and(|recovery| recovery.kind == RecoveryKind::UsageLimit);
    let thread = choose(tx, thread, asked.model, asked.effort, limited)?;
    let lead = if limited { after_a_limit() } else { CARRY_ON.into() };
    take_up(tx, &thread, &cut, &lead, "Resumed interrupted work")
}

/// Another model or effort for a turn that a usage limit stopped, of those that its account has.
fn choose(
    tx: &mut Tx,
    thread: Thread,
    model: Option<Option<String>>,
    effort: Option<Option<String>>,
    limited: bool,
) -> Result<Thread> {
    let model = model.unwrap_or_else(|| thread.model.clone());
    let is_same = model == thread.model;
    // An effort is one of its model.
    let effort = effort.unwrap_or_else(|| thread.effort.clone().filter(|_| is_same));
    if is_same && effort == thread.effort {
        return Ok(thread);
    }
    if !limited || thread.agent_session_id.is_some() {
        refuse!(
            "the model or reasoning effort can only change when resuming an ordinary conversation after a usage limit"
        );
    }
    models::check(tx, &thread, model.as_deref(), effort.as_deref())?;
    tx.edit(thread.id, |thread: &mut Thread| {
        thread.speed = thread.speed.take().filter(|_| is_same);
        (thread.model, thread.effort) = (model, effort);
        thread.selection_version += 1;
    })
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
    if retry.kind != RetryKind::Capacity {
        stay(tx, retry.turn_id)?;
    } else {
        give_up(tx, thread_id)?;
        let message = Trouble::of(tx, thread_id)?.refusal;
        ends::end(tx, retry.turn_id, End::Said(Outcome::Failed { why: Failure::Other, message }), None)?;
        goals::stopped(tx, thread_id)?;
    }
    Ok(Cancelled { cancelled: true })
}

/// Nothing goes on after a turn that was to be tried again: whoever waited for that hears how it ended.
pub fn stay(tx: &mut Tx, turn: TurnId) -> Result<()> {
    let turn = tx.get::<Turn>(turn)?;
    give_up(tx, turn.thread_id)?;
    left(tx, &turn)?;
    goals::stopped(tx, turn.thread_id)
}

/// A turn does not go on after all: whoever waited for its end hears of it.
fn left(tx: &mut Tx, turn: &Turn) -> Result<()> {
    team::ended(tx, turn)?;
    read_letters(tx, turn.thread_id)?;
    pump(tx, turn.thread_id)?;
    mochis::rested(tx, turn)
}
