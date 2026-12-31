//! The lines that tell how things went, for whoever reads the log as a timeline. Each has a name that stays, for
//! `boite logs` and the reports sort by it. What goes wrong elsewhere is said with [`log!`](crate::error::log), which
//! the owner's clients hear of. Of these they only hear what [`news`] says, and that a turn failed.
//!
//! They hold no word of a person or an agent, and of a refusal only what the client was told.

use super::{FACT, clean, keep};
use crate::{error::Error, hub::ClientId, router::Caller, store::Tx, turns::End, words};
use agents::{Failure, Outcome};
use api::{
    Problem, ThreadId, Time, TurnId,
    core::Named,
    logs::{Level, Line, Origin},
    threads::Thread,
    turns::{Turn, TurnStatus},
};
use parking_lot::Mutex;
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

/// A call that takes longer is worth a line, and one much longer a warning.
const SLOW: Duration = Duration::from_secs(1);
const STUCK: Duration = Duration::from_secs(10);
/// These hold their answer until something happens, so how long they took says nothing of the core.
const HELD: [&str; 31] = [
    "accounts.login",
    "agents.decision.request",
    "brain.sync",
    "browser.",
    "collaboration.send",
    "collaboration.wait",
    "coordination.wait",
    "core.update",
    "delegation.send",
    "delegation.wait",
    "devices.",
    "imports.run",
    "mcp.login",
    "panel.",
    "plugins.install",
    "plugins.uninstall",
    "providers.dryRun",
    "providers.install",
    "providers.update",
    "questions.ask",
    "scratch.cleanup",
    "secrets.ask",
    "secrets.use",
    "speech.install",
    "speech.stream",
    "speech.transcribe",
    "talk.wait",
    "threads.wait",
    "transcripts.",
    "window.",
    "workflows.wait",
];

/// A line of an agent that is none of its protocol. Its message is theirs, not of the core.
pub const PRINTED: &str = "provider.output";

/// What the interface shows of its own among the lines.
const MEMORY_REFUSED: &str = "memory.refused";

/// The turns that run.
static ATTEMPTS: Mutex<Option<HashMap<TurnId, Attempt>>> = Mutex::new(None);

/// A turn that an agent has.
struct Attempt {
    /// How often it was given to one, and when the last time was.
    count: u32,
    began: Instant,
    /// What that one said on its error stream. It can repeat what a person wrote, and is kept apart for that.
    complaint: String,
}

impl Attempt {
    fn new() -> Self {
        Self { count: 0, began: Instant::now(), complaint: String::new() }
    }

    /// Why it failed, without that.
    fn technical<'a>(&self, why: &'a str) -> &'a str {
        let before = why.strip_suffix(&*self.complaint).filter(|_| !self.complaint.is_empty());
        before.map_or(why, |before| before.trim_end_matches([':', ' ']))
    }
}

/// One line: its source and its name, what it says, and what else is known.
struct Said<'a> {
    level: Level,
    name: (&'a str, &'a str),
    message: String,
    at: Time,
    thread: Option<ThreadId>,
    turn: Option<TurnId>,
    took: Option<Duration>,
    data: Value,
    is_news: bool,
}

impl Said<'_> {
    fn new<'a>(level: Level, source: &'a str, event: &'a str, message: String) -> Said<'a> {
        let (at, name) = (Time::now(), (source, event));
        Said { level, name, message, at, thread: None, turn: None, took: None, data: Value::Null, is_news: false }
    }

    fn of(self, turn: &Turn) -> Self {
        Self { thread: Some(turn.thread_id), turn: Some(turn.id), ..self }
    }

    fn with(self, data: Value) -> Self {
        Self { data, ..self }
    }

    fn write(self) {
        let Self { level, name: (source, event), message, at, thread, turn, took, data, is_news } = self;
        // A fact that nobody knows is left out.
        let known = |data: Map<String, Value>| data.into_iter().filter(|(_, value)| !value.is_null()).collect();
        let line = Line {
            level,
            at,
            source: source.into(),
            event: event.into(),
            message,
            thread_id: thread,
            turn_id: turn,
            duration_ms: took.map(|took| took.as_millis() as f64),
            data: if let Value::Object(data) = data { Some(known(data)) } else { None },
        };
        keep(Origin::Core, line, is_news);
    }
}

fn seconds(took: Duration) -> String {
    format!("{} s", (took.as_secs_f64() * 10.0).round() / 10.0)
}

pub fn queued(turn: &Turn) {
    let said = Said::new(Level::Info, "scheduler", "turn.queued", "Turn queued".into()).of(turn);
    Said { at: turn.queued_at, ..said }.write();
}

pub fn started(turn: &Turn) {
    let waited = turn.started_at.map(|at| at - turn.queued_at).unwrap_or_default();
    let late =
        if waited >= Duration::from_secs(1) { format!(" after {} in the queue", seconds(waited)) } else { "".into() };
    let run = &turn.execution;
    let data = json!({ "queuedMs": waited.as_millis() as u64, "effort": run.effort, "accountId": run.account_id });
    Said::new(Level::Info, "turns", "turn.started", format!("Turn started{late}")).of(turn).with(data).write();
}

/// An agent is given the turn: a first time, or once more.
pub fn attempted(turn: &Turn, thread: &Thread, protocol: Value) {
    let count = {
        let mut attempts = ATTEMPTS.lock();
        let attempt = attempts.get_or_insert_default().entry(turn.id).or_insert_with(Attempt::new);
        (attempt.count, attempt.began) = (attempt.count + 1, Instant::now());
        attempt.count
    };
    let run = &turn.execution;
    let why = if count == 1 { "first attempt" } else { "once more" };
    let (model, mode) = (run.model.as_deref().unwrap_or("default model"), json!(run.permission_mode));
    let session = if thread.session_id.is_some() { "resuming session" } else { "new session" };
    let message = format!(
        "Attempt {count} ({why}) on {} {model}, {session}, permission mode {}",
        run.provider_id,
        mode.as_str().unwrap_or_default()
    );
    let data = json!({
        "attempt": count, "why": why, "protocol": protocol, "accountId": run.account_id,
        "resume": thread.session_id.is_some(), "permissionMode": mode, "effort": run.effort, "speed": run.speed,
    });
    Said::new(Level::Info, "turns", "turn.attempt.started", message).of(turn).with(data).write();
}

/// What the agent of a turn that ends said on its error stream meanwhile.
pub fn complained(turn: TurnId, complaint: &str) {
    if let Some(attempt) = ATTEMPTS.lock().as_mut().and_then(|attempts| attempts.get_mut(&turn)) {
        attempt.complaint = complaint.trim().into();
    }
}

/// How that went. The turn may go on with another one. The line is written once the journal is let go: to print it and
/// look for secrets in it takes as long as some twenty questions to the journal.
pub fn attempt_ended(tx: &mut Tx, turn: &Turn, how: &End) {
    let attempts = ATTEMPTS.lock();
    // One that no agent was given.
    let Some(last) = attempts.as_ref().and_then(|attempts| attempts.get(&turn.id)) else { return };
    let (status, is_lost, cause) = match how {
        End::Said(Outcome::Done) => ("done", false, None),
        End::Said(Outcome::Stopped) | End::StartsOver | End::HadOldKey | End::Swaps => ("stopped", false, None),
        End::Said(Outcome::Failed { why, message }) => ("error", matches!(why, Failure::Lost), Some(message)),
        End::GaveWay { why } | End::Cut { why, .. } => ("error", false, Some(why)),
    };
    let (level, took, attempt) =
        (if cause.is_some() { Level::Warn } else { Level::Info }, last.began.elapsed(), last.count);
    let lost = if is_lost { ", the agent lost its session" } else { "" };
    let cause = cause.map(|cause| format!(": {}", last.technical(cause))).unwrap_or_default();
    drop(attempts);
    let message = format!("Attempt {attempt} ended {status} after {}{lost}{cause}", seconds(took));
    let data = json!({
        "attempt": attempt, "status": status, "sessionLost": is_lost,
        "outputTokens": turn.usage.map(|usage| usage.output_tokens),
    });
    let said = Said::new(level, "turns", "turn.attempt.finished", message).of(turn).with(data);
    let said = Said { took: Some(took), ..said };
    tx.then(|_| said.write());
}

/// `is_news` is whether a person hears of it at once where it failed.
pub fn finished(turn: &Turn, is_news: bool) {
    let attempt = ATTEMPTS.lock().as_mut().and_then(|attempts| attempts.remove(&turn.id));
    let status = json!(turn.status);
    let level = match turn.status {
        TurnStatus::Error => Level::Error,
        TurnStatus::Stopped => Level::Warn,
        TurnStatus::Queued | TurnStatus::Running | TurnStatus::Done => Level::Info,
    };
    let run = &turn.execution;
    let mut data = json!({ "status": status, "effort": run.effort, "permissionMode": run.permission_mode });
    if let Some(usage) = turn.usage {
        let Value::Object(usage) = json!(usage) else { return };
        let told = ["inputTokens", "outputTokens", "cacheReadTokens", "cacheWriteTokens", "costUsdEquivalent"];
        for (name, value) in usage.into_iter().filter(|(name, _)| told.contains(&&**name)) {
            data[name] = value;
        }
    }
    let message = format!("Turn finished: {}", status.as_str().unwrap_or_default());
    let said = Said::new(level, "turns", "turn.finished", message).of(turn).with(data);
    let took = turn.finished_at.zip(turn.started_at).map(|(end, began)| end - began);
    Said { took, ..said }.write();
    if turn.status == TurnStatus::Error {
        failed(turn, &attempt.unwrap_or_else(Attempt::new), is_news);
    }
}

/// The last words of its agent are often the only cause. They have a line of their own, for the owner.
fn failed(turn: &Turn, attempt: &Attempt, is_news: bool) {
    let (id, agent) = (turn.id, &turn.execution.provider_id);
    let why = attempt.technical(turn.error.as_deref().unwrap_or("unknown error"));
    let said = Said::new(Level::Error, agent, "turn.failed", format!("turn {id} failed: {why}")).of(turn);
    Said { is_news, ..said }.write();
    if let Some(words) = tail(&attempt.complaint) {
        let message = format!(
            "The agent's last {} characters on stderr before turn {id} failed are in data.stderrTail and stay on this machine",
            words.chars().count()
        );
        let data = json!({ "stderrTail": words });
        Said::new(Level::Warn, agent, "turn.failed.stderr", message).of(turn).with(data).write();
    }
}

/// A model refuses to write the memory of the mochis, for a reason that lasts. Their person reads it in these words.
pub fn refused(said: String) {
    Said { is_news: true, ..Said::new(Level::Error, "mochis", MEMORY_REFUSED, said) }.write();
}

/// No turn tells of an agent that ended between two of them, and that nobody ended.
pub fn crashed(thread: ThreadId, agent: &str, how: &str, complaint: &str) {
    let message = format!("the {agent} agent {how} between two turns");
    about(thread, Level::Warn, (agent, "driver.process.crashed"), message, json!({ "stderrTail": tail(complaint) }));
}

/// The end of what an agent said on its error stream, on one line.
fn tail(complaint: &str) -> Option<String> {
    let mut words = complaint.lines().map(str::trim).collect::<Vec<_>>().join(" | ");
    words::keep_end(&mut words, FACT);
    Some(words).filter(|words| !words.is_empty())
}

/// A call that was answered: one that failed, that was refused, or that took long.
pub fn answered(method: &str, caller: Caller, took: Duration, error: Option<&Error>) {
    let (method, principal) = (seen(method, 100), caller.principal());
    let data = json!({ "method": method, "principal": principal });
    let said = match error {
        Some(Error::Internal(why)) => Said::new(Level::Error, "rpc", "rpc.failed", format!("{method} failed: {why:?}")),
        Some(error) => {
            let Problem { code, message, .. } = error.problem();
            let message = format!("{method} refused with code {code}: {}", seen(&message, 300));
            let data = json!({ "method": method, "code": code, "principal": principal });
            Said { data, ..Said::new(Level::Debug, "rpc", "rpc.refused", message) }
        }
        None if took < SLOW => return,
        None => {
            let is_held = HELD.iter().any(|held| method.starts_with(held));
            let level = if took >= STUCK && !is_held { Level::Warn } else { Level::Debug };
            Said::new(level, "rpc", "rpc.slow", format!("{method} took {} to answer", seconds(took)))
        }
    };
    let said = if said.data.is_null() { said.with(data) } else { said };
    let thread = if let Caller::Agent(thread) = caller { Some(thread) } else { None };
    Said { thread, took: Some(took), ..said }.write();
}

/// Someone who speaks to this core: how a timeline names them.
pub struct Peer {
    client: ClientId,
    caller: Caller,
    /// What their program calls itself.
    program: String,
    version: String,
    is_near: bool,
}

impl Peer {
    pub fn new(client: ClientId, caller: Caller, program: &Named, is_near: bool) -> Self {
        Self { client, caller, program: seen(&program.name, 100), version: seen(&program.version, 40), is_near }
    }

    fn said(&self, level: Level, event: &'static str, message: String, more: Value) -> Said<'static> {
        let mut data = json!({
            "connectionId": self.client.to_string(), "principal": self.caller.principal(), "client": self.program,
            "remote": !self.is_near,
        });
        if let (Some(data), Value::Object(more)) = (data.as_object_mut(), more) {
            data.extend(more);
        }
        let thread = if let Caller::Agent(thread) = self.caller { Some(thread) } else { None };
        // Every command that an agent types opens a connection of its own.
        let level = if thread.is_some() { Level::Debug } else { level };
        Said { thread, ..Said::new(level, "connections", event, message).with(data) }
    }

    pub fn came(&self) {
        let Self { client, caller, program, version, is_near } = self;
        let place = if *is_near { "on this machine" } else { "over the network" };
        let message = format!("Connection {client} said hello as {} from {program} {place}", caller.principal());
        self.said(Level::Info, "connection.hello", message, json!({ "clientVersion": version })).write();
    }

    /// `code` is what the client closed it with, if it said one.
    pub fn left(&self, after: Duration, how: &str, code: Option<u16>) {
        let Self { client, caller, program, .. } = self;
        let how = code.map_or_else(|| how.to_owned(), |code| format!("the client closed it with {code}"));
        let message = format!(
            "Connection {client} of {} from {program} closed after {}: {how}",
            caller.principal(),
            seconds(after)
        );
        // Anything but a farewell is worth a look.
        let level = if code.is_some_and(|code| code > 1001) { Level::Warn } else { Level::Info };
        Said { took: Some(after), ..self.said(level, "connection.closed", message, json!({ "code": code })) }.write();
    }
}

/// Someone who was not let in, in the words they were told. After the first ones of a minute it is only a detail: who
/// comes back in a loop must not fill the log with warnings.
pub fn turned_away(program: &str, is_near: bool, why: &str) {
    static SAID: Mutex<(i64, u32)> = Mutex::new((0, 0));
    let count = {
        let (minute, count) = &mut *SAID.lock();
        let now = Time::now().0 / 60_000;
        *count = if *minute == now { *count + 1 } else { 1 };
        *minute = now;
        *count
    };
    let place = if is_near { "on this machine" } else { "over the network" };
    let (program, why) = (seen(program, 100), seen(why, 300));
    let message = format!("A connection from {program} {place} was refused at hello: {why}");
    let level = if count <= 10 { Level::Warn } else { Level::Debug };
    let data = json!({ "reason": why, "client": program, "remote": !is_near });
    Said::new(level, "connections", "connection.hello-refused", message).with(data).write();
}

/// The names of what changed, with the switches and the numbers among them. What a person typed stays out.
pub fn settings_changed(before: &Map<String, Value>, now: &Map<String, Value>) {
    let changed: Vec<_> = now.iter().filter(|(name, value)| before.get(*name) != Some(value)).collect();
    let names: Vec<_> = changed.iter().map(|(name, _)| name.as_str()).collect();
    if names.is_empty() {
        return;
    }
    let mut data = json!({ "keys": words::start(&names.join(","), 300) });
    for (name, value) in changed.iter().filter(|(_, value)| value.is_boolean() || value.is_number()).take(15) {
        data[*name] = (*value).clone();
    }
    let message = format!("Settings changed: {}", names.join(", "));
    Said::new(Level::Info, "settings", "settings.changed", message).with(data).write();
}

/// A line of one part of the core that has a name.
pub fn told(level: Level, source: &str, event: &str, message: String, data: Value) {
    Said::new(level, source, event, message).with(data).write();
}

/// The same, about a conversation.
pub fn about(thread: ThreadId, level: Level, (source, event): (&str, &str), message: String, data: Value) {
    Said { thread: Some(thread), ..Said::new(level, source, event, message) }.with(data).write();
}

/// The same, which the owner's clients hear of.
pub fn news(thread: ThreadId, level: Level, (source, event): (&str, &str), message: String, data: Value) {
    let said = Said::new(level, source, event, message).with(data);
    Said { thread: Some(thread), is_news: true, ..said }.write();
}

/// The same, about a turn.
pub fn about_turn(turn: &Turn, level: Level, (source, event): (&str, &str), message: String, data: Value) {
    Said::new(level, source, event, message).of(turn).with(data).write();
}

/// What a stranger sent, on one line.
pub fn seen(text: &str, most: usize) -> String {
    let plain: String = text.chars().filter(|c| !c.is_control() && !matches!(c, '\u{200b}'..='\u{202e}')).collect();
    let text = clean(plain.trim(), most);
    if text.is_empty() { "unknown".into() } else { text }
}
