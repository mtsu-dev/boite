//! Going on after a failure: which ones the core tries again by itself, when, and what a person can do about it.
//!
//! The row of a conversation says what is planned (`retry`) and what can go on (`recovery`). How often it was tried is
//! a [`Trouble`], which only the core needs. A turn that begins leaves both behind.

mod choice;

use super::{
    add,
    after::{Cause, go_on_after, look_for_folder},
    alone::labelled,
    begin::{can_run, is_held},
    check,
    ends::{self, Again, End, can_resume},
    last, left, limited, made, new_turn, opening, pump, queue, remember, run, say, stop, switched, tell,
};
use crate::{
    accounts, background,
    error::{Result, log, refuse},
    messages,
    mochis::{self, Source},
    origin,
    store::{Db, Document, Tx},
    talk, tasks, team,
    timers::{self, Timer},
};
use agents::{Command, Outcome, Prompt};
use api::{
    ThreadId, Time, TurnId,
    messages::{Part, Role, Text},
    threads::{Phase, Thread, ThreadStatus},
    turns::{Held, Operation, RecoverParams, Recovery, RecoveryKind, ResumeParams, Retry, RetryKind, Turn, TurnStatus},
};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// How long to leave a provider that has no room, one try after the other.
const NO_ROOM: [Duration; 3] = [Duration::from_secs(30), Duration::from_secs(120), Duration::from_secs(300)];

/// How long to leave an agent that is being changed.
const HELD: Duration = Duration::from_secs(15);

/// The same for one that did not even start.
const START: [Duration; 2] = [Duration::from_millis(500), Duration::from_secs(1)];
/// The same when the system had no process left to give: there is one once others end.
const FULL: [Duration; 6] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(30),
    Duration::from_secs(60),
];

pub const CARRY_ON: &str = "Continue the current task from where it stopped. Verify interrupted work and give your final \
                        answer if finished.";

/// Stands before the words of a person that follow those of a script.
const BY_USER: &str = "[Boite: the user added this.]";

pub fn after_a_limit() -> String {
    format!("A usage limit interrupted the previous turn. {CARRY_ON}")
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Trouble {
    /// How often its turn found no room, and in what words.
    refused: usize,
    pub(super) refusal: String,
    /// How often in a row it was cut, and by what the last time.
    pub cut: usize,
    pub cause: Option<Cause>,
    /// How often its agent went away before it said a word.
    unborn: usize,
    /// The turn that looks at what its agent had left running as it ended.
    pub review: Option<TurnId>,
    /// Its agent had lost the conversation, and another was told it.
    told_again: bool,
    /// The last reset it went on after, and how many times it already tried again after that reset.
    pub reset: Option<Time>,
    pub limit_tries: usize,
    /// How it goes on before the reset it waits for.
    pub ahead: limited::Ahead,
    pub first: First,
    /// The turn that a person let be: only they go on with it.
    pub let_be: Option<TurnId>,
    /// The turn that its agent began by itself: its session holds what it was answering.
    pub own: Option<TurnId>,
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

impl Trouble {
    /// Its next limit is the first one.
    pub fn forget_limit(&mut self) {
        (self.reset, self.limit_tries, self.ahead) = (None, 0, limited::Ahead::default());
    }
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
    let is_limit = retry.kind == RetryKind::UsageLimit;
    tx.edit(turn.thread_id, |thread: &mut Thread| thread.retry = Some(retry))?;
    if is_limit { limited::watch(tx, turn.thread_id) } else { Ok(()) }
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

/// Whether an agent that did not start says that the system had no process or thread left to give, in the words of Unix
/// or of Node. A file that another program holds is refused in the same words, so it has to name what it did, unless it
/// is the host that `could_not_run` it.
pub fn is_full(said: &str, could_not_run: bool) -> bool {
    let said = said.to_lowercase();
    let says = |words: &[&str]| words.iter().any(|words| said.contains(words));
    says(&["resource temporarily unavailable", "eagain"]) && (could_not_run || says(&["spawn", "fork", "thread"]))
}

/// The agent could not start, for a reason that goes away by itself: the turn starts another, unless it did often enough
/// or a person stopped it. One for which the system `is_full` has more patience.
pub fn start_again(tx: &mut Tx, turn: TurnId, why: &str, is_full: bool) -> Result<bool> {
    let turn = tx.get::<Turn>(turn)?;
    let is_stopped = r#"SELECT 1 FROM commands WHERE thread = ?1 AND data = '"Interrupt"'"#;
    if tx.one::<i64>(is_stopped, [turn.thread_id])?.is_some() {
        return Ok(false);
    }
    let trouble = note(tx, turn.thread_id, |trouble| {
        trouble.unborn += 1;
        trouble.refusal = why.into();
    })?;
    let (attempt, delays) = (trouble.unborn, if is_full { &FULL[..] } else { &START });
    let Some(delay) = delays.get(attempt - 1) else { return Ok(false) };
    let (kind, at, attempts) = (RetryKind::Capacity, tx.now + *delay, delays.len());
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

/// The turn was cut short: a person can go on with it, and it goes on alone after an accident. Says whether it does.
pub fn after_cut(tx: &mut Tx, turn: &Turn, again: Again, why: &str) -> Result<bool> {
    if !can_resume(turn) {
        return Ok(false);
    }
    let recovery = Recovery { turn_id: turn.id, kind: RecoveryKind::Interrupted, resets_at: None, detail: None };
    tx.edit(turn.thread_id, |thread: &mut Thread| (thread.retry, thread.recovery) = (None, Some(recovery)))?;
    match again {
        Again::Closed | Again::IfAsked => Ok(false),
        Again::AfterCrash => go_on_after(tx, turn, Cause::Crash),
        Again::HandedOver(_) => go_on_after(tx, turn, Cause::Restart),
        Again::AfterError => {
            let failed = turn.clone();
            tx.then(move |app| drop(host::task::spawn(look_for_folder(app, failed))));
            go_on_after(tx, turn, Cause::Error(why.trim().into()))
        }
    }
}

/// The moment came to try again.
pub fn due(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let Some(thread) = tx.find::<Thread>(thread)? else { return Ok(()) };
    let Some(retry) = thread.retry.clone() else { return Ok(()) };
    let turn = tx.get::<Turn>(retry.turn_id)?;
    let is_limit = retry.kind == RetryKind::UsageLimit;
    if is_limit && is_held(tx, &thread)? {
        // A turn that waits is not asked again whether it still may: its plan, the settings and its agent can change.
        return limited::defer(tx, thread.id, tx.now + HELD);
    }
    if is_limit && limited::still_waits(tx, &thread, &turn)? {
        return Ok(());
    }
    if retry.kind != RetryKind::Capacity && mochis::holds(tx, thread.id, Source::Resume)? {
        give_up(tx, thread.id)?;
        return stop::left(tx, &turn);
    }
    if retry.kind != RetryKind::Capacity && team::is_let_be(tx, thread.id)? {
        return limited::rest(tx, &thread, &turn, "the user paused its subagent team");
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
            let is_gone = tx.one::<i64>("SELECT 1 FROM runs WHERE id = ?1", [thread.id])?.is_none();
            if is_gone && !is_known(tx, &turn)? {
                return open_again(tx, &turn);
            }
            return say_again(tx, &turn, "Model capacity interrupted the last attempt.");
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

/// Whether the session of its agent has what the turn is for: it began to answer, or began the turn by itself.
fn is_known(tx: &Tx, turn: &Turn) -> Result<bool> {
    Ok(Trouble::of(tx, turn.thread_id)?.own == Some(turn.id) || messages::answered(tx, turn.id)?)
}

/// Tells the agent what the turn is for again, or to go on with it once it had begun to answer.
pub fn say_again(tx: &mut Tx, turn: &Turn, why: &str) -> Result<()> {
    let command = if is_known(tx, turn)? {
        let text = format!("{why} Continue from where you stopped.");
        Command::Prompt(Prompt { text, ..Prompt::default() })
    } else {
        opening(tx, turn)?
    };
    tell(tx, turn.thread_id, &command)
}

/// The name under which the turn is kept that takes up the work of another.
fn next_of(cut: TurnId) -> String {
    format!("resume/{cut}")
}

pub fn is_taken_up(db: &Db, cut: TurnId) -> Result<bool> {
    Ok(made::<TurnId>(db, Some(&next_of(cut)))?.is_some())
}

/// Another turn takes up the work of one that was cut.
pub fn take_up(tx: &mut Tx, thread: &Thread, cut: &Turn, lead: &str, label: &str) -> Result<Turn> {
    let key = next_of(cut.id);
    if let Some(turn) = made::<TurnId>(tx, Some(&key))? {
        return tx.get(turn);
    }
    let turn = new_turn(thread, tx.now, Some(Operation::Resume));
    let activity = messages::activity_of(tx, cut.id)?;
    let lead = format!("{lead}{}", tasks::reminder(tx, thread.id)?);
    let mut parts = vec![Part::Text(Text { activity, ..labelled(lead, label) })];
    // The agent of a turn that never answered may not have heard what it was for. One that fails again is told anew.
    let again = cut.execution.operation == Some(Operation::Resume);
    if again || !messages::answered(tx, cut.id)? {
        let asked = if again { stated(tx, cut)? } else { cut.id };
        let (mut text, mut attachments) = messages::request(tx, asked)?;
        let mut by_script = origin::script_of(tx, messages::opening(tx, asked)?)?.is_some();
        let mut added = messages::added(tx, asked)?;
        if asked != cut.id {
            added.extend(messages::added(tx, cut.id)?);
        }
        for message in added {
            let (more, files) = messages::said(tx, message)?;
            let from = origin::script_of(tx, message)?;
            // After the words of a script, those of a person say whose they are.
            let is_user = messages::head(tx, message)?.role == Role::User;
            let is_turned = is_user && from.is_none() && by_script;
            let more = if is_turned { format!("{BY_USER}\n{more}") } else { origin::told(from.as_ref(), more) };
            text += &format!("\n\n{more}");
            // Letters say by themselves who wrote them.
            by_script = if is_user { from.is_some() } else { by_script };
            attachments.extend(files);
        }
        let mut said = messages::sent(text, attachments).into_iter();
        if let (Some(Part::Text(lead)), Some(Part::Text(prompt))) = (parts.first_mut(), said.next()) {
            lead.text += &format!("\n\n{}", prompt.text);
        }
        parts.extend(said);
    }
    // As when a person writes: after a stop, letters reach its agent again.
    talk::resumed(tx, thread.id)?;
    say(tx, &turn, Role::System, &parts)?;
    queue(tx, &turn)?;
    remember(tx, Some(&key), turn.id)?;
    mochis::taken_up(tx, cut.id, turn.id)?;
    let now = tx.now;
    tx.edit(thread.id, |thread: &mut Thread| {
        (thread.retry, thread.recovery) = (None, None);
        if matches!(thread.status, ThreadStatus::Idle | ThreadStatus::Error) {
            (thread.status, thread.updated_at) = (ThreadStatus::Queued, now);
        }
    })?;
    pump(tx, thread.id)?;
    tx.get(turn.id)
}

/// The turn whose request a resumed one goes on with.
pub fn stated(db: &Db, resumed: &Turn) -> Result<TurnId> {
    let sql = "SELECT id FROM turns WHERE thread = ?1 AND queued <= ?2
        AND data ->> '$.execution.operation' IS NOT 'resume' ORDER BY queued DESC, rowid DESC LIMIT 1";
    Ok(db.one(sql, (resumed.thread_id, resumed.queued_at))?.unwrap_or(resumed.id))
}

/// A person goes on with the last turn, whatever was planned for it.
pub fn resume(tx: &mut Tx, asked: ResumeParams) -> Result<Turn> {
    if let Some(turn) = made::<TurnId>(tx, Some(&next_of(asked.turn_id)))? {
        let turn = tx.get::<Turn>(turn)?;
        choice::check_again(tx, &tx.get(turn.thread_id)?, &turn, &asked)?;
        return Ok(turn);
    }
    let thread = tx.get::<Thread>(asked.thread_id)?;
    check(tx, &thread, asked.expected_selection_version)?;
    accounts::check_login(tx, thread.account_id)?;
    // One that Boite itself stopped has not failed, and can go on as well.
    let is_offered = |turn: &Turn| thread.recovery.as_ref().is_some_and(|recovery| recovery.turn_id == turn.id);
    let can_go_on = |turn: &Turn| turn.status == TurnStatus::Error || is_offered(turn);
    let cut = last(tx, thread.id)?.filter(|turn| turn.id == asked.turn_id && can_go_on(turn));
    let Some(cut) = cut.filter(can_resume) else {
        refuse!(
            { "says": "resume-late", "field": "turnId", "threadId": thread.id, "turnId": asked.turn_id },
            "turnId must name the latest interrupted turn of this thread"
        );
    };
    let limited = thread.recovery.as_ref().is_some_and(|recovery| recovery.kind == RecoveryKind::UsageLimit);
    let other = choice::choose(tx, &thread, &asked, limited)?;
    let lead = if limited { after_a_limit() } else { CARRY_ON.into() };
    let turn = take_up(tx, other.as_ref().unwrap_or(&thread), &cut, &lead, "Resumed interrupted work")?;
    if other.is_none() {
        return Ok(turn);
    }
    note(tx, thread.id, Trouble::forget_limit)?;
    tx.edit(turn.id, |turn: &mut Turn| turn.execution.frozen_selection = Some(true))
}

/// A person says what becomes of a prompt that waited through a long absence.
pub fn recover(tx: &mut Tx, asked: RecoverParams) -> Result<Turn> {
    let turn = tx.get::<Turn>(asked.turn_id)?;
    if turn.thread_id != asked.thread_id || turn.queue_hold.is_none() {
        refuse!({ "says": "prompt-gone" }, "This prompt no longer waits for you.");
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

#[cfg(test)]
mod tests {
    use super::is_full;

    #[test]
    fn a_lock_is_not_a_system_without_processes() {
        const NONE: &str = "Resource temporarily unavailable (os error 11)";
        assert!(is_full(&format!("failed to spawn thread: {NONE}"), false));
        assert!(is_full("bash: fork: retry: Resource temporarily unavailable", false));
        assert!(is_full("Error: spawn /usr/bin/git EAGAIN", false));
        assert!(!is_full(&format!("could not lock the session file: {NONE}"), false));
        assert!(is_full(&format!("/usr/bin/agent: {NONE}"), true), "the host itself could not start it");
        assert!(!is_full("/usr/bin/agent: No such file or directory", true));
    }
}
