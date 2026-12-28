//! What agents leave running once they have answered: commands, other agents, watches.
//!
//! What runs is part of the [run](crate::turns) of its agent, and goes with it. What ended is a document.

use crate::{
    error::Result,
    goals, messages,
    mochis::{self, Source},
    store::{Db, Document, Tx},
    talk, team,
    timers::{self, Timer},
    turns, words,
};
use agents::{Background, Command};
use api::{
    MessageId, ThreadId, TurnId,
    messages::{Head, MessageState, Part, Role, Text},
    threads::{
        BackgroundChanged, BackgroundEnd, BackgroundRecord, BackgroundState, BackgroundTask, BackgroundWork,
        Interruption, Thread,
    },
    turns::{Operation, Turn, TurnStatus},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{slice, time::Duration};

/// How many of those that ended are remembered.
const KEPT: usize = 100;
/// How much is told of one that was lost.
const LONGEST: usize = 1200;
/// How long an agent has to go on by itself once what it left running is over.
const GRACE: Duration = Duration::from_secs(30);

#[derive(Default, Serialize, Deserialize)]
struct Ended(Vec<BackgroundRecord>);

impl Document for Ended {
    const NAME: &'static str = "background";
    type Id = ThreadId;
}

/// What the next prompts have to say of what ended with an agent.
#[derive(Default, Serialize, Deserialize)]
struct Lost {
    #[serde(default)]
    losses: Vec<Loss>,
}

#[derive(Serialize, Deserialize)]
struct Loss {
    text: String,
    /// The message that shows it, and what that says.
    shown: Option<(i64, String)>,
    /// The turn that says it now. It is said again when that one fails.
    said: Option<TurnId>,
    /// Its message went with this prompt, which failed. The same prompt again says it again, any other one drops it.
    again: Option<String>,
}

impl Loss {
    fn waits(&self) -> bool {
        self.said.is_none() && self.again.is_none()
    }
}

impl Document for Lost {
    const NAME: &'static str = "losses";
    type Id = ThreadId;
}

pub fn running(db: &Db, thread: ThreadId) -> Result<Vec<BackgroundRecord>> {
    let known = db.one::<Option<String>>("SELECT data -> 'background' FROM runs WHERE id = ?1", [thread])?.flatten();
    Ok(known.map(|known| serde_json::from_str(&known)).transpose()?.unwrap_or_default())
}

pub fn ended(db: &Db, thread: ThreadId) -> Result<Vec<BackgroundRecord>> {
    Ok(Ended::of(db, thread)?.0)
}

/// What ended in the Boite before this one, and what its agent has yet to be told of it. The message that shows it may be
/// gone.
pub fn take_over(
    tx: &mut Tx,
    thread: ThreadId,
    ended: Vec<BackgroundRecord>,
    losses: Vec<(MessageId, String)>,
) -> Result<()> {
    if !ended.is_empty() {
        Ended(ended).put(tx, thread)?;
    }
    for (message, line) in losses {
        let shown = tx.one::<i64>("SELECT seq FROM messages WHERE id = ?1 AND thread = ?2", (message, thread))?;
        owe(tx, thread, untold(&line), shown.map(|at| (at, line)))?;
    }
    Ok(())
}

/// What the next prompt says of a loss that the conversation shows as `line`.
fn untold(line: &str) -> String {
    format!("[Boite: {line} Check the work before rerunning it.]")
}

/// The agent tells what it has running now. What it no longer tells of has ended, one way or another.
pub fn follow(
    tx: &mut Tx,
    thread_id: ThreadId,
    parent_turn_id: Option<TurnId>,
    known: &mut Vec<BackgroundRecord>,
    told: Vec<Background>,
) -> Result<()> {
    let (now, all) = (tx.now, ended(tx, thread_id)?);
    let thread = tx.get::<Thread>(thread_id)?;
    // One that is over does not run again because a list comes late.
    let is_over = |id: &str| {
        all.iter().any(|record| {
            record.task.id == id
                && record.session_generation == thread.session_generation
                && parent_turn_id.is_none_or(|turn| record.parent_turn_id == Some(turn))
        })
    };
    let mut before = std::mem::take(known);
    for Background { id, kind, description, tool_id } in told {
        let same = before.iter().position(|record| record.task.id == id).map(|index| before.remove(index));
        if same.is_none() && is_over(&id) {
            continue;
        }
        let started_at = same.as_ref().map_or(now, |same| same.task.started_at);
        let task = BackgroundTask { id, kind, description, tool_id, started_at };
        known.push(match same {
            Some(same) => BackgroundRecord { task, observed_at: now, ..same },
            None => BackgroundRecord {
                task,
                thread_id,
                provider_id: thread.provider_id.clone(),
                session_generation: thread.session_generation,
                parent_turn_id,
                checkpoint_turn_id: None,
                state: BackgroundState::Running,
                observed_at: now,
                finished_at: None,
                reason: None,
            },
        });
    }
    finish(tx, thread_id, before, BackgroundState::Ended, BackgroundEnd::NoLongerReported, known)?;
    tell(tx, thread_id, known)
}

/// The agent tells how one of them ended. It may be gone from its list, or not yet.
pub fn over(
    tx: &mut Tx,
    thread: ThreadId,
    known: &mut Vec<BackgroundRecord>,
    id: &str,
    state: BackgroundState,
) -> Result<()> {
    let why = BackgroundEnd::ProviderReported;
    if let Some(index) = known.iter().position(|record| record.task.id == id) {
        let gone = vec![known.remove(index)];
        finish(tx, thread, gone, state, why, known)?;
        return tell(tx, thread, known);
    }
    let mut all = ended(tx, thread)?;
    let unsure =
        |record: &&mut BackgroundRecord| record.task.id == id && record.reason == Some(BackgroundEnd::NoLongerReported);
    let Some(record) = all.iter_mut().rev().find(unsure) else { return Ok(()) };
    (record.state, record.reason) = (state, Some(why));
    (record.observed_at, record.finished_at) = (tx.now, Some(tx.now));
    Ended(all).put(tx, thread)?;
    wakes(tx, thread, known)?;
    tell(tx, thread, known)
}

/// Once nothing of it runs any more, an agent at rest has a while to go on by itself.
fn wakes(tx: &mut Tx, thread: ThreadId, left: &[BackgroundRecord]) -> Result<()> {
    if !left.is_empty() || turns::has_running(tx, thread)? {
        return Ok(());
    }
    let at = tx.now + GRACE;
    timers::set(tx, &Timer::Woken(thread), at)?;
    team::wakes_by(tx, thread, at)
}

/// The same where nobody was there to see that end: it came under a turn that says nothing of the task, or under
/// another core, whose agent may be `gone` as well.
pub fn rested(tx: &mut Tx, thread: ThreadId, gone: bool) -> Result<()> {
    if tx.get::<Thread>(thread)?.wake.is_some() || !running(tx, thread)?.is_empty() {
        return Ok(());
    }
    wakes(tx, thread, &[])?;
    if gone { timers::hasten(tx, &Timer::Woken(thread), tx.now) } else { Ok(()) }
}

/// What a turn had left running that ended since without being done, and what became of it.
pub fn left_by(db: &Db, turn: &Turn) -> Result<Option<(String, Interruption)>> {
    let mut left = ended(db, turn.thread_id)?;
    left.retain(|record| record.checkpoint_turn_id == Some(turn.id) && record.state != BackgroundState::Completed);
    let why = |record: &BackgroundRecord| match (record.reason, record.state) {
        (Some(BackgroundEnd::SessionEnded), _) => Interruption::SessionEnded,
        (Some(BackgroundEnd::CoreRestarted), _) => Interruption::CoreRestarted,
        (Some(BackgroundEnd::NoLongerReported), _) => Interruption::NoLongerReported,
        (_, BackgroundState::Cancelled) => Interruption::Cancelled,
        _ => Interruption::Error,
    };
    let is_gone = |why: &Interruption| matches!(why, Interruption::SessionEnded | Interruption::CoreRestarted);
    let Some(why) = left.iter().map(why).find(is_gone).or_else(|| left.first().map(why)) else { return Ok(None) };
    Ok(Some((names(&left), why)))
}

/// What some of them are about.
pub fn names(records: &[BackgroundRecord]) -> String {
    let mut names = vec![];
    for BackgroundRecord { task, .. } in records {
        let name = match task.description.trim() {
            "" => task.kind.word(),
            name => name,
        };
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names.join(", ")
}

/// Its agent is about to be closed, because a person stopped all of it.
pub fn cancel(tx: &mut Tx, thread: ThreadId, known: &mut Vec<BackgroundRecord>) -> Result<()> {
    if known.is_empty() {
        return Ok(());
    }
    finish(tx, thread, std::mem::take(known), BackgroundState::Cancelled, BackgroundEnd::SessionEnded, known)?;
    tell(tx, thread, known)
}

/// Its agent went away under it, and under what else that one had. The conversation says so, and so does its next prompt.
pub fn lose(
    tx: &mut Tx,
    thread: ThreadId,
    known: &mut Vec<BackgroundRecord>,
    more: Vec<String>,
    why: BackgroundEnd,
) -> Result<()> {
    if known.is_empty() && more.is_empty() {
        return Ok(());
    }
    let names = known.iter().map(|record| record.task.description.clone()).chain(more);
    let names =
        names.map(|name| format!("\"{}\"", words::cut(&words::line(&name), LONGEST))).collect::<Vec<_>>().join(", ");
    let text = format!("Background work did not finish before the agent process exited: {names}.");
    let last = "SELECT turn FROM messages WHERE thread = ?1 ORDER BY seq DESC LIMIT 1";
    let shown = tx.one::<TurnId>(last, [thread])?.map(|turn| show(tx, thread, turn, &text)).transpose()?;
    owe(tx, thread, untold(&text), shown.map(|at| (at, text)))?;
    tell_waiting(tx, thread)?;
    let state = if why == BackgroundEnd::CoreRestarted { BackgroundState::Cancelled } else { BackgroundState::Ended };
    finish(tx, thread, std::mem::take(known), state, why, known)?;
    tell(tx, thread, known)
}

fn show(tx: &mut Tx, thread_id: ThreadId, turn_id: TurnId, text: &str) -> Result<i64> {
    say(tx, thread_id, turn_id, text, ("backgroundLost", json!(true)))
}

/// `more` tells the clients what it is.
fn say(tx: &mut Tx, thread_id: ThreadId, turn_id: TurnId, text: &str, more: (&str, Value)) -> Result<i64> {
    let (id, role, state) = (MessageId::new(), Role::System, MessageState::Complete);
    let head = Head { id, thread_id, turn_id, role, state, created_at: tx.now };
    let more = [(more.0.to_string(), more.1)].into_iter().collect();
    messages::add(tx, head, &[Part::Text(Text { text: text.into(), more, ..Text::default() })])
}

/// Its agent is about to be closed, because its program is replaced. The conversation says so, and so does what its agent
/// is told next.
pub fn replaced(tx: &mut Tx, thread: ThreadId, known: &mut Vec<BackgroundRecord>) -> Result<()> {
    let Some(provider) = known.first().map(|record| record.provider_id.clone()) else { return Ok(()) };
    let name = tx.app.providers.get(&provider).map_or(provider, |provider| provider.name.clone());
    let text = format!(
        "An update of {name} ended your background work ({}). Check its result and start again what did not finish, then \
         go on with your task.",
        names(known)
    );
    leave(tx, thread, &text)?;
    let last = "SELECT turn FROM messages WHERE thread = ?1 ORDER BY seq DESC LIMIT 1";
    // A turn that stands still says it itself, when it goes on.
    if !turns::has_running(tx, thread)?
        && let Some(turn) = tx.one::<TurnId>(last, [thread])?
    {
        let label = format!("Background work ended by the {name} update");
        say(tx, thread, turn, &text, ("displayText", json!(label)))?;
    }
    // Nobody else hears of it: whoever left it goes on.
    cancel(tx, thread, known)
}

/// The next prompt of a conversation begins with this.
pub fn leave(tx: &mut Tx, thread: ThreadId, text: &str) -> Result<()> {
    owe(tx, thread, text.into(), None)
}

fn owe(tx: &mut Tx, thread: ThreadId, text: String, shown: Option<(i64, String)>) -> Result<()> {
    let mut lost = Lost::of(tx, thread)?;
    lost.losses.push(Loss { text, shown, said: None, again: None });
    lost.put(tx, thread)
}

/// The prompt that waits for another process of the agent was written before this was known.
fn tell_waiting(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let Some((seq, mut command, turn)) = waiting(tx, thread)? else { return Ok(()) };
    if turns::says_loss(tx, &turn, &mut command)? { write(tx, seq, &command) } else { Ok(()) }
}

fn waiting(tx: &Tx, thread: ThreadId) -> Result<Option<(i64, Command, Turn)>> {
    let sql = "SELECT seq, data FROM commands WHERE thread = ?1 AND data LIKE '{\"Prompt\"%' ORDER BY seq LIMIT 1";
    let waiting = tx.all(sql, [thread], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))?.pop();
    let (Some((seq, data)), Some(turn)) = (waiting, turns::running(tx, thread)?) else { return Ok(None) };
    Ok(Some((seq, serde_json::from_str(&data)?, turn)))
}

fn write(tx: &mut Tx, seq: i64, command: &Command) -> Result<()> {
    tx.execute("UPDATE commands SET data = ?1 WHERE seq = ?2", (serde_json::to_string(command)?, seq))?;
    Ok(())
}

/// These ended, and the process that was about to read it is gone. The next one does, once: in the prompt that waits for
/// it, else in a turn of its own, or with the next prompt when nothing may begin one now.
pub fn hand_on(tx: &mut Tx, thread: ThreadId, records: &[BackgroundRecord]) -> Result<()> {
    let named = records.iter().map(|record| {
        let how = match record.state {
            BackgroundState::Completed => "completed",
            BackgroundState::Error => "failed",
            BackgroundState::Cancelled => "cancelled",
            BackgroundState::Running | BackgroundState::Ended => "ended",
        };
        format!(" \"{}\" ({how}).", words::cut(&words::line(&names(slice::from_ref(record))), LONGEST))
    });
    let named = named.collect::<String>();
    let text =
        format!("[Boite: background work of yours ended while your session was replaced.{named} Check its result.]");
    if turns::active(tx, thread)?.is_empty()
        && !talk::is_held(tx, thread)?
        && !mochis::holds(tx, thread, Source::Background)?
    {
        return turns::go_on(tx, thread, Operation::Background, text, "Background work finished");
    }
    // Said in that turn whatever it is about, or its agent would wait for an end that nobody tells it.
    if let Some((seq, Command::Prompt(mut prompt), turn)) = waiting(tx, thread)?
        && !messages::is_command(&prompt.text)
    {
        prompt.text = format!("{text}\n\n{}", prompt.text);
        write(tx, seq, &Command::Prompt(prompt))?;
        let mut lost = Lost::of(tx, thread)?;
        lost.losses.push(Loss { text, shown: None, said: Some(turn.id), again: None });
        return lost.put(tx, thread);
    }
    leave(tx, thread, &text)
}

/// Whether the prompt of this turn says something of it already, and says it again when it is told again.
pub fn is_told_in(db: &Db, turn: &Turn) -> Result<bool> {
    Ok(Lost::of(db, turn.thread_id)?.losses.iter().any(|loss| loss.said == Some(turn.id)))
}

/// What the prompt of this turn has to say of it.
pub fn say_loss(tx: &mut Tx, turn: &Turn) -> Result<Option<String>> {
    let mut lost = Lost::of(tx, turn.thread_id)?;
    if lost.losses.is_empty() {
        return Ok(None);
    }
    let prompt = messages::said(tx, messages::opening(tx, turn.id)?)?.0;
    lost.losses.retain(|loss| loss.again.as_ref().is_none_or(|again| *again == prompt));
    for loss in &mut lost.losses {
        loss.said = Some(turn.id);
        if let (Some(_), Some((at, text))) = (loss.again.take(), &mut loss.shown) {
            *at = show(tx, turn.thread_id, turn.id, text)?;
        }
    }
    let said = lost.losses.iter().map(|loss| &*loss.text).collect::<Vec<_>>().join("\n\n");
    lost.put(tx, turn.thread_id)?;
    Ok((!said.is_empty()).then_some(said))
}

/// Whether the next prompt has something to say of it.
pub fn owes_loss(db: &Db, thread: ThreadId) -> Result<bool> {
    Ok(Lost::of(db, thread)?.losses.iter().any(Loss::waits))
}

/// Messages of a conversation were taken out, from this prompt on. What a person no longer reads there is not said
/// either, unless they only try once more what an agent ended over.
pub fn cut(tx: &mut Tx, thread: ThreadId, prompt: i64) -> Result<()> {
    let mut lost = Lost::of(tx, thread)?;
    if lost.losses.is_empty() {
        return Ok(());
    }
    let turn = tx.get::<Turn>(messages::head(tx, prompt)?.turn_id)?;
    let after = "SELECT 1 FROM messages WHERE thread = ?1 AND seq > ?2 AND turn <> ?3";
    let is_last = tx.one::<i64>(after, (turn.thread_id, prompt, turn.id))?.is_none();
    let failed = (is_last && turn.status == TurnStatus::Error).then_some(turn.id);
    let asked = messages::said(tx, prompt)?.0;
    let mut kept = vec![];
    for mut loss in lost.losses {
        let shown = loss.shown.as_ref().map(|(at, _)| messages::head(tx, *at)).transpose()?;
        match shown.filter(|head| head.thread_id != thread) {
            None => kept.push(loss),
            Some(head) if Some(head.turn_id) == failed => {
                loss.again = Some(asked.clone());
                kept.push(loss);
            }
            Some(_) => {}
        }
    }
    lost.losses = kept;
    lost.put(tx, thread)
}

/// A turn is over. What it had to say of a loss was heard only if it went well.
pub fn turn_over(tx: &mut Tx, turn: &Turn, went_well: bool) -> Result<()> {
    let mut lost = Lost::of(tx, turn.thread_id)?;
    if lost.losses.iter().all(|loss| loss.said != Some(turn.id)) {
        return Ok(());
    }
    if went_well {
        lost.losses.retain(|loss| loss.said != Some(turn.id));
    }
    lost.losses.iter_mut().filter(|loss| loss.said == Some(turn.id)).for_each(|loss| loss.said = None);
    lost.put(tx, turn.thread_id)
}

/// There is nothing to say of it any more.
pub fn forget_loss(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    Lost::forget(tx, thread)
}

/// Some of them run no more, and these still do.
fn finish(
    tx: &mut Tx,
    thread: ThreadId,
    gone: Vec<BackgroundRecord>,
    state: BackgroundState,
    reason: BackgroundEnd,
    left: &[BackgroundRecord],
) -> Result<()> {
    if gone.is_empty() {
        return Ok(());
    }
    let now = tx.now;
    if matches!(reason, BackgroundEnd::NoLongerReported | BackgroundEnd::ProviderReported) {
        wakes(tx, thread, left)?;
    } else {
        // Whoever stopped it knows.
        let is_known = state == BackgroundState::Cancelled && reason == BackgroundEnd::SessionEnded;
        team::work_ended(tx, thread, &gone, reason, !is_known)?;
    }
    let mut all = ended(tx, thread)?;
    let (reason, finished_at) = (Some(reason), Some(now));
    all.extend(gone.into_iter().map(|record| BackgroundRecord {
        state,
        reason,
        observed_at: now,
        finished_at,
        ..record
    }));
    all.drain(..all.len().saturating_sub(KEPT));
    Ended(all).put(tx, thread)?;
    goals::look(tx, thread)
}

fn tell(tx: &mut Tx, thread_id: ThreadId, running: &[BackgroundRecord]) -> Result<()> {
    let mut kinds = vec![];
    for record in running {
        if !kinds.contains(&record.task.kind) {
            kinds.push(record.task.kind);
        }
    }
    let since = running.iter().map(|record| record.task.started_at).min();
    let work = since.map(|since| BackgroundWork { kinds, since });
    if tx.get::<Thread>(thread_id)?.background_work != work {
        tx.edit(thread_id, |thread: &mut Thread| {
            thread.background_work = work;
            turns::rest(thread);
        })?;
    }
    let tasks = running.iter().map(|record| record.task.clone()).collect();
    let history = [ended(tx, thread_id)?, running.to_vec()].concat();
    tx.emit(&BackgroundChanged { thread_id, tasks, history });
    team::changed(tx, thread_id);
    Ok(())
}
