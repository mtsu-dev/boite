//! DeepSeek Harness, `dsh`, through the server of its own SDK, and with a module of Boite in it.
//!
//! A prompt is taken, and then waited for: the answer to that says where the conversation can go on from. Its model is
//! behind the core, which holds the key and knows who serves it, so nothing here signs in to anything. A request that
//! fails leaves a process nobody can count on: the next prompt has another one.

mod asks;
mod events;
mod launch;

use crate::{
    Codec, Command, Event, Failure, Out, Outcome, Prompt, Session,
    read::{string, words},
    rpc::{Fault, Message, Rpc},
    uuid, written,
};
use api::{
    messages::{Part, Tool},
    threads::Phase,
    turns::Usage,
};
use asks::Card;
pub use launch::{address, launch};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json, value::RawValue};
use std::{collections::BTreeMap, mem::take, time::Duration};

/// The one name it has for its model, whichever its conversation is on: it finds what was said before under that name,
/// also once another source serves it. This was the first of them, and older conversations have it.
pub const ROUTE: &str = "opencode_go/deepseek-v4.1-flash";
/// How hard that thinks, from the least on, and what it does when nobody says.
pub const EFFORTS: [&str; 4] = ["off", "low", "high", "max"];
const MOST: &str = "max";
/// What its window holds.
const WINDOW: u64 = 1_000_000;
/// How long it has to answer each thing that comes before a turn.
const ANSWERS: Duration = Duration::from_secs(30);
/// How long it has for the first of them. On BoiteOS its box comes before it does, and a launcher that gets none tries
/// for 30 seconds before it says why.
const BEGINS: Duration = Duration::from_secs(90);
/// How the server that Boite speaks to calls itself.
const SERVER: &str = "deepseek-harness-sdk-runtime";

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Dsh {
    session: Session,
    rpc: Rpc<Asked>,
    /// It said something of the turn since the core last asked.
    #[serde(skip)]
    is_heard: bool,
    state: State,
    /// Its name for the conversation. dsh knows it from the first prompt on.
    id: Option<String>,
    /// What it has not been told yet, in order.
    waiting: Vec<Command>,
    turn: Turn,
}

/// What a request was for.
#[derive(Clone, Debug, Serialize, Deserialize)]
enum Asked {
    Hello,
    /// The conversation up to the point it goes back to, in a copy of this name.
    Copy(String),
    Open,
    Prompt,
    Compact,
    /// The end of the turn.
    Wait,
    Steer(Prompt),
    Effort,
    /// The effort of the turn that runs.
    Tuned(Option<String>),
    Stop,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
enum State {
    #[default]
    Opening,
    Ready,
    /// It has a prompt, and did not say yet that it takes it.
    Starting,
    Running,
    Compacting,
    /// Nothing more comes of this process.
    Spent,
}

/// What only matters until the turn is over.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Turn {
    used: Usage,
    calls: BTreeMap<String, Tool>,
    cards: BTreeMap<String, Card>,
    error: Option<String>,
    is_stopped: bool,
    /// dsh said that it did all it was asked.
    is_complete: bool,
    /// A summary took the place of what was said.
    is_shorter: bool,
    /// How much of what was added did not come back yet, and the end of the turn when it came before that.
    steers: usize,
    end: Option<Value>,
}

impl Asked {
    fn method(&self) -> &'static str {
        match self {
            Self::Hello => "initialize",
            Self::Copy(_) => "boite/fork",
            Self::Open => "session/resume",
            Self::Prompt => "session/prompt",
            Self::Compact => "session/query",
            Self::Wait => "session/wait",
            Self::Steer(_) => "boite/steer",
            Self::Effort | Self::Tuned(_) => "boite/effort",
            Self::Stop => "boite/stop",
        }
    }
}

impl Dsh {
    pub fn open(session: &Session, out: &mut Out) -> Self {
        let mut dsh = Self { session: session.clone(), ..Self::default() };
        let mut hello = selection(session);
        hello["cwd"] = json!(session.cwd);
        hello["approvalRequests"] = json!(true);
        hello["capabilities"] = json!({ "userQuestions": true });
        dsh.ask(Asked::Hello, hello, out);
        dsh
    }

    fn ask(&mut self, to: Asked, params: Value, out: &mut Out) {
        self.rpc.ask(out, to.method(), params, to);
    }

    /// Asks something of the conversation.
    fn order(&mut self, to: Asked, mut params: Value, out: &mut Out) {
        params["sessionId"] = json!(self.id);
        self.ask(to, params, out);
    }

    fn answer(&mut self, to: Asked, result: Result<Value, Fault>, out: &mut Out) {
        let method = to.method();
        match (to, result) {
            (Asked::Steer(prompt), told) => {
                self.turn.steers = self.turn.steers.saturating_sub(1);
                if told.is_ok_and(|told| told["accepted"] == true) {
                    return self.over(out);
                }
                out.untold(&prompt);
                self.over(out);
            }
            // It is for the next turn then.
            (Asked::Tuned(_), Err(_)) => {}
            (Asked::Tuned(effort), Ok(_)) => out.event(Event::Effort(effort)),
            (_, Err(fault)) => self.fail(format!("dsh {method}: {}", fault.message), out),
            (Asked::Hello, Ok(told)) if told["serverInfo"]["name"] != SERVER => {
                self.fail("Expected the dsh SDK runtime".into(), out);
            }
            (Asked::Hello, Ok(_)) => self.greeted(out),
            (Asked::Copy(copy), Ok(_)) => {
                self.id = Some(copy);
                self.resume(out);
            }
            (Asked::Open, Ok(told)) if told["missing"] == true => {
                let message = "dsh session no longer exists".into();
                self.end(Outcome::Failed { why: Failure::Lost, message }, out);
                self.state = State::Spent;
            }
            (Asked::Open, Ok(_)) => {
                self.name(None, out);
                self.state = State::Ready;
            }
            (Asked::Prompt, Ok(told)) if !told["messageId"].is_string() => {
                self.fail("dsh did not accept the prompt".into(), out);
            }
            (Asked::Prompt, Ok(_)) => {
                self.name(None, out);
                self.state = State::Running;
                self.order(Asked::Wait, json!({}), out);
                if self.turn.is_stopped {
                    self.order(Asked::Stop, json!({}), out);
                }
            }
            (Asked::Compact, Ok(told)) => self.compacted(&told["execution"]["result"], out),
            (Asked::Wait, Ok(told)) => {
                self.turn.end = Some(told);
                self.over(out);
            }
            (Asked::Effort | Asked::Stop, Ok(_)) => {}
        }
    }

    /// It runs, and has the conversation to find again.
    fn greeted(&mut self, out: &mut Out) {
        self.id = self.session.resume.clone();
        match (&self.id, &self.session.resume_at) {
            (None, _) => self.state = State::Ready,
            (Some(_), None) => self.resume(out),
            (Some(id), Some(at)) => {
                let copy = uuid('4');
                let at = at.parse::<u64>().unwrap_or(u64::MAX);
                let params = json!({ "sessionId": id, "at": at, "into": copy });
                self.ask(Asked::Copy(copy), params, out);
            }
        }
    }

    fn resume(&mut self, out: &mut Out) {
        let mode = launch::preset(self.session.permission_mode);
        self.order(Asked::Open, json!({ "permissionMode": mode }), out);
    }

    fn name(&self, resume_at: Option<String>, out: &mut Out) {
        out.events.extend(self.id.clone().map(|id| Event::Session { id, resume_at }));
    }

    /// Tells it whatever it can take now.
    fn go_on(&mut self, out: &mut Out) {
        while let Some(next) = self.waiting.first() {
            let starts = matches!(next, Command::Prompt(_) | Command::Compact);
            match self.state {
                State::Opening | State::Starting => return,
                State::Running | State::Compacting if starts => return,
                State::Running | State::Compacting | State::Ready | State::Spent => {}
            }
            match self.waiting.remove(0) {
                Command::Prompt(prompt) => {
                    self.id.get_or_insert_with(|| uuid('4'));
                    self.state = State::Starting;
                    self.order(Asked::Prompt, json!({ "contentBlocks": blocks(prompt) }), out);
                    out.event(Event::phase(Phase::Waiting));
                }
                Command::Compact => {
                    let command = Prompt { text: "/compact".into(), ..Prompt::default() };
                    self.id.get_or_insert_with(|| uuid('4'));
                    self.state = State::Compacting;
                    self.order(Asked::Compact, json!({ "contentBlocks": blocks(command) }), out);
                }
                Command::Steer(prompt) if self.takes() => {
                    let kept = Prompt { added: prompt.added, ..Prompt::default() };
                    self.turn.steers += 1;
                    self.order(Asked::Steer(kept), json!({ "contentBlocks": blocks(prompt) }), out);
                }
                Command::Steer(prompt) => out.untold(&prompt),
                Command::Interrupt | Command::Answer { .. } => {}
            }
        }
    }

    /// Whether the turn still hears what is added to it.
    fn takes(&self) -> bool {
        let Turn { is_stopped, is_complete, error, end, .. } = &self.turn;
        self.state == State::Running && !is_stopped && !is_complete && error.is_none() && end.is_none()
    }

    fn stop(&mut self, out: &mut Out) {
        match self.state {
            State::Starting | State::Running => {
                self.turn.is_stopped = true;
                self.cancel_all(out);
                if self.state == State::Running {
                    self.order(Asked::Stop, json!({}), out);
                }
            }
            // It is ended.
            State::Compacting => {}
            // It has not even heard of the turn.
            State::Opening | State::Ready | State::Spent => self.end(Outcome::Stopped, out),
        }
    }

    fn compacted(&mut self, told: &Value, out: &mut Out) {
        let says = words(&told["text"]);
        if told["kind"] != "success" {
            // It works on all the same, and may have left something running.
            self.turn.error = Some(if says.is_empty() { "Expected a dsh compact command" } else { says }.into());
        } else if !self.turn.is_shorter {
            let notice = json!({ "kind": "nothing_to_compact" });
            out.event(Event::part(Part::Notice { notice, detail: says.into() }));
        }
        // It may be at something else by now, which says when it is over.
        self.turn.is_complete |= self.state == State::Compacting;
        self.order(Asked::Wait, json!({}), out);
    }

    /// The turn is over, once dsh said so and answered all that was added to it.
    fn over(&mut self, out: &mut Out) {
        let Some(told) = self.turn.end.take_if(|_| self.turn.steers == 0) else { return };
        let Turn { is_stopped, is_complete, error, .. } = &mut self.turn;
        let outcome = match error.take() {
            _ if *is_stopped => Outcome::Stopped,
            Some(message) => failed(message),
            None if *is_complete => Outcome::Done,
            None => return self.fail("dsh ended without a turn result".into(), out),
        };
        if let Some(tokens) = told["tokens"].as_u64().filter(|tokens| *tokens > 0) {
            out.event(Event::Context { tokens, window: Some(WINDOW), breakdown: None });
        }
        let entry = string(&told["entry"]).filter(|entry| entry.parse::<u64>().is_ok());
        if entry.is_some() && outcome == Outcome::Done {
            self.name(entry, out);
        }
        self.state = State::Ready;
        self.end(outcome, out);
    }

    fn fail(&mut self, message: String, out: &mut Out) {
        self.waiting.retain(|command| matches!(command, Command::Steer(_)));
        self.end(failed(message), out);
        self.state = State::Spent;
    }

    fn end(&mut self, outcome: Outcome, out: &mut Out) {
        self.cancel_all(out);
        let turn = take(&mut self.turn);
        for command in take(&mut self.waiting) {
            if let Command::Steer(prompt) = command {
                out.untold(&prompt);
            }
        }
        out.event(Event::Done(if turn.is_stopped { Outcome::Stopped } else { outcome }));
    }
}

impl Codec for Dsh {
    fn line(&mut self, line: &str, out: &mut Out) {
        match self.rpc.read(line) {
            Some(Message::Notice { method, params }) => self.notice(&method, &params, out),
            Some(Message::Request { id, method, params }) => self.asks(&id, &method, &params, out),
            Some(Message::Answer { to, result }) => self.answer(to, result, out),
            None => {}
        }
        self.go_on(out);
    }

    fn command(&mut self, command: Command, out: &mut Out) {
        match command {
            Command::Answer { ask, reply } => self.reply(&ask, reply, out),
            Command::Interrupt => self.stop(out),
            command => self.waiting.push(command),
        }
        self.go_on(out);
    }

    /// The effort alone changes as it runs, and only in a conversation that dsh knows.
    fn adapt(&mut self, from: &Session, to: &Session, out: &mut Out) -> bool {
        let is_near = Session { effort: to.effort.clone(), ..from.clone() } == *to;
        let is_known = matches!(self.state, State::Ready | State::Running) && self.id.is_some();
        if !is_near || !is_known {
            return false;
        }
        self.session = to.clone();
        self.order(Asked::Effort, json!({ "selection": selection(to) }), out);
        true
    }

    fn retune(&mut self, from: &Session, to: &Session, out: &mut Out) {
        if from.effort == to.effort || !matches!(self.state, State::Starting | State::Running) {
            return;
        }
        let effort = to.effort.clone();
        self.session.effort = effort.clone();
        self.order(Asked::Tuned(effort), json!({ "selection": selection(to) }), out);
    }

    fn is_heard(&mut self) -> bool {
        take(&mut self.is_heard)
    }

    fn is_spent(&self) -> bool {
        self.state == State::Spent
    }

    fn unanswered(&self) -> Option<(String, Duration)> {
        let waits = matches!(self.state, State::Opening | State::Starting);
        let asked = self.rpc.unanswered().next().filter(|_| waits)?;
        let limit = if matches!(asked, Asked::Hello) { BEGINS } else { ANSWERS };
        Some((format!("dsh did not answer {}", asked.method()), limit))
    }

    /// Nothing stops a summary.
    fn hears(&self) -> bool {
        self.state != State::Compacting
    }

    fn steers(&self) -> bool {
        self.state != State::Compacting && (self.state != State::Running || self.takes())
    }

    fn save(&self) -> Box<RawValue> {
        written(self)
    }
}

/// The model, and how hard it is to think.
fn selection(session: &Session) -> Value {
    json!({ "provider": launch::VENDOR, "model": ROUTE, "reasoningEffort": session.effort.as_deref().unwrap_or(MOST) })
}

/// What a prompt is for dsh: its images, then its words.
fn blocks(prompt: Prompt) -> Vec<Value> {
    let (text, images) = prompt.split();
    let image = |(mime_type, data)| json!({ "type": "image", "data": data, "mimeType": mime_type });
    let words = (!text.is_empty()).then(|| json!({ "type": "text", "text": text }));
    images.into_iter().map(image).chain(words).collect()
}

fn failed(message: String) -> Outcome {
    let says = |signs: &[&str]| signs.iter().any(|sign| message.contains(sign));
    let why = if says(&["429", "500", "502", "503", "529", "overloaded"]) { Failure::Busy } else { Failure::Other };
    Outcome::Failed { why, message }
}

#[cfg(test)]
mod tests;
