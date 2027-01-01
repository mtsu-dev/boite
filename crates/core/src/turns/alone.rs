//! Turns that no person asked for: the agent goes on because something it left running ended, or because it had asked
//! to be [woken](wake), or because a goal or a loop [is not over](go_on_alone).

use super::{
    active, after::is_after_error, asked, check, check_images, clock, has_running, is_ping, new_turn, picked, pump,
    queue, resume, review, run::Run, running, say, shown_last, started, stop, warm,
};
use crate::{
    error::Result,
    goals, import,
    letters::{self, Mail},
    messages,
    mochis::{self, Source},
    moves, pulls,
    store::Tx,
    talk, threads,
    timers::{self, Timer},
    wakes, workflows,
};
use agents::{Command, Prompt};
use api::{
    MessageId, ThreadId, Time, TurnId,
    activity::ActivityTurn,
    composer::Choice,
    letters::{Letter, Origin},
    messages::{Attachment, Head, MessageState, Part, Role, SentFrom, Text, Tool},
    threads::{Thread, Wake},
    turns::{Operation, Turn, TurnStatus},
};
use serde_json::json;
use std::time::Duration;

/// The call an agent makes to be woken.
pub const WAKE: &str = "ScheduleWakeup";
/// How long an agent that still runs has to wake by itself, or to go on once what it left running is over.
const GRACE: Duration = Duration::from_secs(30);

/// Writes a turn whose first words are not a person's.
pub fn add(tx: &mut Tx, thread: ThreadId, operation: Operation, text: String, label: &str) -> Result<Turn> {
    let thread = tx.get::<Thread>(thread)?;
    if operation == Operation::Delegation && thread.parent_thread_id.is_some() {
        // Its parent has it go on, which is over a stop as a person's words are.
        talk::resumed(tx, thread.id)?;
    }
    let turn = new_turn(&thread, tx.now, Some(operation));
    say(tx, &turn, Role::System, &[Part::Text(labelled(text, label))])?;
    queue(tx, &turn)?;
    Ok(turn)
}

/// The first turn of a conversation that the agent of another one starts.
pub fn begin_with(tx: &mut Tx, thread: &Thread, brief: Text) -> Result<()> {
    asked(tx, thread.id, &brief.text)?;
    let turn = new_turn(&tx.get(thread.id)?, tx.now, None);
    say(tx, &turn, Role::User, &[Part::Text(brief)])?;
    queue(tx, &turn)?;
    pump(tx, thread.id)
}

/// A line of the core in a conversation, under what was last said in it. Before anything was, it is under no turn that
/// there is.
pub fn note(tx: &mut Tx, thread_id: ThreadId, line: Part) -> Result<()> {
    let turn_id = shown_last(tx, thread_id)?.map_or_else(TurnId::new, |turn| turn.id);
    let (role, state, created_at) = (Role::System, MessageState::Complete, tx.now);
    messages::add(tx, Head { id: MessageId::new(), thread_id, turn_id, role, state, created_at }, &[line]).map(drop)
}

/// Has an agent go on when nothing else runs.
pub fn go_on(tx: &mut Tx, thread: ThreadId, operation: Operation, text: String, label: &str) -> Result<()> {
    add(tx, thread, operation, text, label)?;
    pump(tx, thread)
}

/// A turn of a goal or a loop, on what that was written for if a person said so. It says what a person would type, and
/// its agent is [told](goals::told) more.
pub fn go_on_alone(
    tx: &mut Tx,
    thread: &Thread,
    own: ActivityTurn,
    said: String,
    files: Vec<Attachment>,
    choice: Option<Choice>,
    from: Option<SentFrom>,
) -> Result<Turn> {
    let (mut on, is_chosen) = (thread.clone(), choice.is_some());
    choice.map_or(Ok(()), |choice| picked::be_on(tx, &mut on, choice))?;
    check(tx, &on, None)?;
    check_images(tx, &on, &files)?;
    threads::forget_rewound(tx, thread.id)?;
    if own.iteration == 1 {
        asked(tx, thread.id, goals::task(own.kind, &said))?;
    }
    let mut turn = new_turn(&on, tx.now, None);
    turn.execution.frozen_selection = is_chosen.then_some(true);
    let mut parts = messages::sent(said, files);
    if let Some(Part::Text(text)) = parts.first_mut() {
        (text.activity, text.sent_from) = (Some(own), from);
    }
    say(tx, &turn, Role::User, &parts)?;
    queue(tx, &turn)?;
    pump(tx, thread.id)?;
    Ok(turn)
}

/// Stops that one of them, if it is not over.
pub fn stop_own(tx: &mut Tx, thread: ThreadId, own: ActivityTurn) -> Result<()> {
    for turn in active(tx, thread)? {
        if messages::activity_of(tx, turn.id)? == Some(own) {
            stop(tx, &turn)?;
        }
    }
    Ok(())
}

/// Has the agent of a conversation read the letters that wait for it: now if it takes additions to its turn, else in a
/// turn of its own once it is free. What a workflow has to say comes first, in a turn that names it, then the
/// [jobs](wakes) that ended.
pub fn read_letters(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    if moves::is_held(tx, thread)? && !has_running(tx, thread)? || import::holds(tx, thread)? {
        return Ok(());
    }
    if warm::makes_way(tx, thread)? {
        return Ok(());
    }
    if active(tx, thread)?.is_empty() && is_called(tx, thread)? {
        return resume::due(tx, thread);
    }
    if active(tx, thread)?.is_empty()
        && let Some((text, label)) = workflows::news(tx, thread)?
    {
        go_on(tx, thread, Operation::Delegation, text, &label)?;
    }
    wakes::read(tx, thread)?;
    if !letters::waits(tx, thread)? {
        return Ok(());
    }
    if !active(tx, thread)?.is_empty() {
        review(tx, thread);
        return Ok(());
    }
    let reader = tx.get::<Thread>(thread)?;
    let is_result = |letter: &Letter| letter.origin == Origin::Result;
    let from = if letters::waiting(tx, thread)?.iter().all(is_result) { Source::Team } else { Source::Letters };
    // One that waits to try again will read them after that.
    let is_new = clock::is_new(tx, &reader)?;
    if reader.retry.is_none()
        && !mochis::holds(tx, thread, from)?
        && let Some(Mail { said, letters }) = letters::take(tx, &reader, true)?
    {
        let mut turn = new_turn(&reader, tx.now, Some(letters::operation(&letters)));
        turn.execution.opens_request = is_new.then_some(true);
        let message = say(tx, &turn, Role::System, &[Part::Text(said)])?;
        queue(tx, &turn)?;
        letters::give(tx, &reader, &letters, message)?;
        pump(tx, thread)?;
    }
    Ok(())
}

/// Whether somebody has a word for an agent that waits to go on after an error. A turn about that word alone would drop
/// what the error cut, so it goes on at once and hears of both.
fn is_called(tx: &Tx, thread: ThreadId) -> Result<bool> {
    let reader = tx.get::<Thread>(thread)?;
    Ok(is_after_error(tx, &reader)? && (workflows::tells(tx, thread)? || letters::calls(tx, &reader)?))
}

/// The letters that wait for an agent, at the end of what somebody asks of it now.
pub fn join_letters(tx: &mut Tx, turn: &Turn, prompt: &mut Prompt) -> Result<()> {
    use Operation::{Compact, Coordination, Delegation, Keepalive};
    let is_apart = matches!(turn.execution.operation, Some(Compact | Coordination | Delegation | Keepalive));
    // A command of the agent stands alone.
    if is_apart || prompt.text.starts_with('/') {
        return Ok(());
    }
    if turn.execution.operation == Some(Operation::Resume)
        && let Some((news, label)) = workflows::news(tx, turn.thread_id)?
    {
        prompt.text = format!("{}\n\n{news}", prompt.text);
        say(tx, turn, Role::System, &[Part::Text(labelled(news, &label))])?;
    }
    let reader = tx.get::<Thread>(turn.thread_id)?;
    let Some(Mail { said, letters }) = letters::take(tx, &reader, false)? else { return Ok(()) };
    prompt.text = format!("{}\n{}", prompt.text, said.text);
    let message = say(tx, turn, Role::System, &[Part::Text(said)])?;
    letters::give(tx, &reader, &letters, message)?;
    letters::begun(tx, turn.id)
}

/// Begins what no turn could be begun for: a wake that is long due, letters, news of pull requests, a goal.
pub fn take_up_rest(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    if tx.get::<Thread>(thread)?.wake.is_some_and(|wake| wake.at <= tx.now) {
        wake(tx, thread)?;
    }
    read_letters(tx, thread)?;
    pulls::rested(tx, thread)?;
    goals::look(tx, thread)
}

/// The letters that wait for an agent in the middle of a turn, as an addition to it.
pub fn slip_letters(tx: &mut Tx, thread: &Thread, turn: TurnId) -> Result<Option<Command>> {
    let turn = tx.get::<Turn>(turn)?;
    // A ping stops for them, and the next turn has them.
    if is_ping(&turn) {
        return Ok(None);
    }
    let Some(Mail { said, letters }) = letters::take(tx, thread, false)? else { return Ok(None) };
    let text = said.text.clone();
    let added = say(tx, &turn, Role::System, &[Part::Text(said)])?;
    letters::slip(tx, thread, &letters, added)?;
    Ok(Some(Command::Steer(Prompt { text, added: Some(added), ..Prompt::default() })))
}

/// Words of the core, of which a person sees only what they are about.
pub fn labelled(text: String, label: &str) -> Text {
    let more = [("displayText".to_string(), json!(label))].into_iter().collect();
    Text { text, more, ..Text::default() }
}

/// The agent has started a turn by itself, which may be what it had asked to be woken for. One that it was about to be
/// given waits behind it.
pub fn begun(tx: &mut Tx, thread: ThreadId, text: String, label: Option<String>, is_wake: bool) -> Result<TurnId> {
    if let Some(turn) = running(tx, thread)? {
        tx.edit(turn.id, |turn: &mut Turn| (turn.status, turn.started_at) = (TurnStatus::Queued, None))?;
        tx.execute("DELETE FROM commands WHERE thread = ?1 AND data NOT LIKE '{\"Steer\"%'", [thread])?;
    }
    let turn = add(tx, thread, Operation::Background, text, label.as_deref().unwrap_or("Background work finished"))?;
    if is_wake {
        woke(tx, thread)?;
    }
    let turn = started(tx, turn.id)?.id;
    resume::note(tx, thread, |trouble| trouble.own = Some(turn))?;
    Ok(turn)
}

/// The agent woke by itself, in a turn of its own or in the one that runs.
pub fn woke(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    tx.edit(thread, |thread: &mut Thread| thread.wake = None).map(drop)
}

/// A turn is over. A wake that came due during it is for the agent itself to take up now, for a moment.
pub fn rested(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let is_due = tx.get::<Thread>(thread)?.wake.is_some_and(|wake| wake.at <= tx.now);
    if is_due { timers::set(tx, &Timer::Wake(thread), tx.now + GRACE) } else { Ok(()) }
}

/// The agent asks to be woken, or no longer wants to be.
pub fn ask(tx: &mut Tx, thread: ThreadId, turn_id: TurnId, call: &Tool) -> Result<()> {
    let text = |name: &str| call.input[name].as_str().map(str::to_string);
    // Nothing wakes a conversation that somebody paused.
    let wake = if call.input["stop"] == true || talk::is_held(tx, thread)? {
        None
    } else {
        let at = tx.now + delay(call);
        timers::set(tx, &Timer::Wake(thread), at)?;
        Some(Wake { at, prompt: text("prompt").unwrap_or_default(), reason: text("reason"), turn_id })
    };
    tx.edit(thread, |thread: &mut Thread| thread.wake = wake).map(drop)
}

/// How long an agent wants to sleep. What its program says that it made of that comes first, as in "(in 95s)": it wakes
/// at a whole minute, and a turn that we began before would do the same work as the one it begins then.
fn delay(Tool { input, output, .. }: &Tool) -> Duration {
    let said = output.as_deref().and_then(|said| said.split_once("(in ")?.1.split_once("s)")?.0.parse::<u32>().ok());
    let asked = || input["delaySeconds"].as_f64().unwrap_or(0.0).clamp(60.0, 3600.0) as u32;
    Duration::from_secs(said.unwrap_or_else(asked).into())
}

pub fn wake(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let Some(Wake { at, prompt, .. }) = tx.find::<Thread>(thread)?.and_then(|thread| thread.wake) else {
        return Ok(());
    };
    // The end of what runs [looks again](rested): its agent may wake by itself in there.
    if has_running(tx, thread)? {
        return Ok(());
    }
    let grace: Time = at + GRACE;
    if tx.find::<Run>(thread)?.is_some() && tx.now < grace {
        return timers::set(tx, &Timer::Wake(thread), grace);
    }
    if mochis::holds(tx, thread, Source::Background)? {
        return Ok(());
    }
    // Its own word for "go on as you were".
    let text = if prompt.is_empty() || prompt.starts_with("<<autonomous-loop") {
        "Your scheduled wake is due: continue the task you were pacing yourself on, and call ScheduleWakeup again if \
         more is left."
            .into()
    } else {
        prompt
    };
    tx.edit(thread, |thread: &mut Thread| thread.wake = None)?;
    go_on(tx, thread, Operation::Background, text, "Scheduled wake")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_sleeps_as_long_as_its_program_says() {
        let call = |seconds: f64, output: Option<&str>| {
            let input = json!({ "delaySeconds": seconds, "prompt": "go on" });
            delay(&Tool { input, output: output.map(str::to_string), ..Tool::default() }).as_secs()
        };
        assert_eq!(call(90.0, Some("Next wakeup scheduled for 13:55:00 (in 95s). Nothing more to do.")), 95);
        assert_eq!([None, Some("Scheduled."), Some("(in a while)")].map(|said| call(90.0, said)), [90; 3]);
        assert_eq!([1.0, 7200.0].map(|seconds| call(seconds, None)), [60, 3600]);
    }
}
