//! Muse Code, as `muse serve` speaks: JSON-RPC, one conversation a process.
//!
//! Boite names every order it gives, and a turn has the name of the order that started it. Words added to a turn that
//! ends before Muse read them start another one by themselves. For Boite, the turn goes on.

mod account;
mod asks;
mod drawn;
mod items;
mod launch;

use crate::{
    Codec, Command, Event, Failure, Out, Outcome, PartEvent, Prompt, Session,
    rpc::{self, Fault, Message, Rpc},
    uuid,
};
use api::{messages::Part, threads::Phase, turns::Usage};
use asks::Wait;
use drawn::Drawn;
use items::Kind;
pub use launch::launch;
use launch::{model, posture};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, mem::take};

/// The one version of its protocol that this speaks.
const SPOKEN: u64 = 1;
/// Whose models Muse is asked for.
const MAKER: &str = "meta";

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Muse {
    rpc: Rpc<Asked>,
    session: Session,
    /// Muse's own name for the conversation.
    name: Option<String>,
    /// Nothing was said in it yet, not even what Boite tells every agent.
    is_new: bool,
    state: State,
    /// What Muse has not been told yet, in order.
    waiting: Vec<Command>,
    turn: Turn,
    /// The model and the approval mode the conversation has now.
    model: String,
    mode: String,
    /// The last summary that was shown. Muse can tell of it again.
    summary: String,
    /// The size of the window, once Muse measured it.
    window: Option<u64>,
}

/// What an answer of Muse is for.
#[derive(Debug, Serialize, Deserialize)]
enum Asked {
    Hello,
    Models,
    Open,
    /// The conversation takes this approval mode, or this model.
    Mode(String),
    Model(String),
    Turn,
    /// Whether the turn takes what is added to it, by the name of the order.
    Steer(String),
    Compact,
    /// Whether it takes the answers to its questions, by their name.
    Answers(String),
    /// Whatever it changes comes as a notice.
    Nothing,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
enum State {
    /// Muse starts, opens the conversation or changes something of it.
    #[default]
    Opening,
    /// It could not, or closed it since. The next prompt opens it again.
    Shut,
    Ready,
    /// A turn was asked for, and has not begun.
    Starting,
    Running(String),
    /// It summarises the conversation, even when the person no longer waits for that.
    Compacting,
}

/// What only matters until the turn is over.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Turn {
    /// The name of the order that started it.
    order: String,
    used: Usage,
    /// What it did, by the id of each item, and what of their texts is shown.
    items: BTreeMap<String, Kind>,
    drawn: Drawn,
    /// The text being written: whether it is reasoning, and which piece of it.
    writing: Option<(bool, String)>,
    /// What was added, until Muse shows that it read it.
    added: Vec<Added>,
    /// How it ended, if Muse does not go on with what was added.
    end: Option<Outcome>,
    /// The person asked for a summary, and waits for it.
    is_compaction: bool,
    /// What Muse waits for, by the id of its card.
    asks: BTreeMap<String, Wait>,
    /// The stage each approval is at.
    stages: BTreeMap<String, Value>,
    /// The answers to the questions that came together, until there are all of them.
    answers: Vec<Value>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Added {
    order: String,
    /// It, without its words.
    prompt: Prompt,
    /// Muse said that it will read it, in this turn or in another.
    is_taken: bool,
}

impl Muse {
    pub fn open(session: &Session, out: &mut Out) -> Self {
        let mut muse = Self { session: session.clone(), name: session.resume.clone(), ..Self::default() };
        let hello = json!({
            "clientInfo": { "name": "boite", "title": "Boite", "version": env!("CARGO_PKG_VERSION") },
            "capabilities": { "userInputDialogs": true },
        });
        muse.rpc.ask(out, "initialize", hello, Asked::Hello);
        muse
    }

    fn order(&mut self, method: &str, params: Value, to: Asked, out: &mut Out) {
        self.named(uuid('7'), method, params, to, out);
    }

    /// Gives an order about the conversation, under a name.
    fn named(&mut self, order: String, method: &str, mut params: Value, to: Asked, out: &mut Out) {
        params["commandId"] = json!(order);
        if let Some(name) = &self.name {
            params["sessionId"] = json!(name);
        }
        self.rpc.ask(out, method, params, to);
    }

    fn answer(&mut self, to: Asked, result: Result<Value, Fault>, out: &mut Out) {
        match (to, result) {
            (Asked::Hello, Ok(told)) => match told["schema"]["version"].as_u64() {
                Some(SPOKEN) => {
                    rpc::notify(out, "initialized", json!({}));
                    self.enter(out);
                }
                other => {
                    let other = other.map_or("an unknown version".into(), |version| format!("version {version}"));
                    let message = format!(
                        "Muse speaks {other} of its protocol, and Boite version {SPOKEN}. Update Muse Code or Boite."
                    );
                    self.shut(Outcome::Failed { why: Failure::Other, message }, out);
                }
            },
            (Asked::Models, Ok(listed)) => out.event(Event::Models(account::models(&listed))),
            (Asked::Open, Ok(told)) => {
                let opened = &told["session"];
                let id = text(&opened["sessionId"]);
                (self.model, self.mode) = (text(&opened["modelId"]), text(&opened["approvalMode"]["mode"]));
                self.is_new = self.name.is_none();
                (self.state, self.name, self.session.resume_at) = (State::Ready, Some(id.clone()), None);
                out.event(Event::Session { id, resume_at: None });
                self.rpc.ask(out, "model/list", json!({}), Asked::Models);
            }
            (Asked::Mode(mode), Ok(_)) => (self.mode, self.state) = (mode, State::Ready),
            (Asked::Model(model), Ok(_)) => (self.model, self.state) = (model, State::Ready),
            (Asked::Compact, Ok(told)) if told["status"] == "noop" => {
                self.compacted(Outcome::Done, Some(items::nothing(&told["reason"])), out);
            }
            (Asked::Compact, Err(fault)) => self.compacted(account::refused(&fault), None, out),
            (Asked::Steer(order), Ok(_)) => {
                self.turn.added.iter_mut().filter(|added| added.order == order).for_each(|added| added.is_taken = true);
            }
            // The turn is over.
            (Asked::Steer(order), Err(_)) => {
                let Some(at) = self.turn.added.iter().position(|added| added.order == order) else { return };
                out.untold(&self.turn.added.remove(at).prompt);
                if self.turn.added.is_empty()
                    && let Some(end) = self.turn.end.take()
                {
                    self.over(end, out);
                }
            }
            (Asked::Answers(prompt), Err(_)) => {
                self.order("userInput/cancel", json!({ "userInputId": prompt }), Asked::Nothing, out);
            }
            (Asked::Hello | Asked::Open, Err(fault)) => self.shut(account::refused(&fault), out),
            (Asked::Mode(_) | Asked::Model(_) | Asked::Turn, Err(fault)) => match account::refused(&fault) {
                lost @ Outcome::Failed { why: Failure::Lost, .. } => self.shut(lost, out),
                refused => self.over(refused, out),
            },
            (Asked::Models, Err(_))
            | (Asked::Turn | Asked::Compact | Asked::Answers(_), Ok(_))
            | (Asked::Nothing, _) => {}
        }
    }

    /// Goes on with the conversation, with a copy of its beginning, or starts one.
    fn enter(&mut self, out: &mut Out) {
        self.state = State::Opening;
        let (method, params) = match (&self.name, &self.session.resume_at) {
            (None, _) => {
                let mode = posture(self.session.permission_mode).0;
                let mut params = json!({ "workspaceRoot": self.session.cwd, "approvalMode": mode });
                if let Some(model) = model(&self.session) {
                    (params["modelId"], params["providerId"]) = (json!(model), json!(MAKER));
                }
                ("session/start", params)
            }
            (Some(_), None) => ("session/resume", json!({ "excludeItems": true })),
            (Some(_), Some(turn)) => {
                ("session/fork", json!({ "cutPoint": { "lastTurnId": turn }, "excludeItems": true }))
            }
        };
        self.order(method, params, Asked::Open, out);
    }

    /// Tells Muse whatever it can take now.
    fn go_on(&mut self, out: &mut Out) {
        while let Some(next) = self.waiting.first() {
            let (is_prompt, starts) = (matches!(next, Command::Prompt(_)), starts(next));
            match self.state {
                State::Shut if starts => return self.enter(out),
                State::Opening | State::Starting => return,
                State::Running(_) | State::Compacting if starts => return,
                State::Shut | State::Ready | State::Running(_) | State::Compacting => {}
            }
            if is_prompt && self.changes(out) {
                return;
            }
            let command = self.waiting.remove(0);
            match (command, self.state.clone()) {
                (Command::Prompt(prompt), _) => self.start(prompt, out),
                (Command::Compact, _) => {
                    self.order("session/compact", json!({}), Asked::Compact, out);
                    (self.state, self.turn.is_compaction) = (State::Compacting, true);
                }
                (Command::Steer(prompt), State::Running(turn)) => {
                    let kept = Prompt { added: prompt.added, ..Prompt::default() };
                    let more = json!({ "expectedTurnId": turn, "input": input(prompt) });
                    let order = uuid('7');
                    self.named(order.clone(), "turn/steer", more, Asked::Steer(order.clone()), out);
                    self.turn.added.push(Added { order, prompt: kept, is_taken: false });
                }
                (Command::Interrupt, State::Running(turn)) => {
                    self.order("turn/interrupt", json!({ "turnId": turn }), Asked::Nothing, out);
                }
                // Nothing stops a summary. The person goes on, and the next prompt waits for it.
                (Command::Interrupt, State::Compacting) if self.turn.is_compaction => {
                    self.end(Outcome::Stopped, out);
                }
                // The turn they were for is over.
                (Command::Steer(prompt), _) => out.untold(&prompt),
                (Command::Interrupt | Command::Answer { .. }, _) => {}
            }
        }
    }

    /// Changes what the conversation has and the next turn should not, one thing at a time.
    fn changes(&mut self, out: &mut Out) -> bool {
        let mode = posture(self.session.permission_mode).0;
        if self.mode != mode {
            self.order("session/setApprovalMode", json!({ "mode": mode }), Asked::Mode(mode.into()), out);
        } else if let Some(model) = model(&self.session).filter(|model| *model != self.model).map(String::from) {
            let which = json!({ "model": { "modelId": model, "providerId": MAKER } });
            self.order("session/setModel", which, Asked::Model(model), out);
        } else {
            return false;
        }
        self.state = State::Opening;
        true
    }

    fn start(&mut self, mut prompt: Prompt, out: &mut Out) {
        if take(&mut self.is_new) && !self.session.instructions.is_empty() {
            prompt.text = format!("{}\n\n{}", self.session.instructions, prompt.text);
        }
        let mut turn = json!({ "input": input(prompt) });
        if let Some(effort) = &self.session.effort {
            turn["reasoningEffort"] = json!(effort);
        }
        self.turn.order = uuid('7');
        self.named(self.turn.order.clone(), "turn/start", turn, Asked::Turn, out);
        self.state = State::Starting;
    }

    fn notice(&mut self, method: &str, params: &Value, out: &mut Out) {
        let is_ours = |id: &Value, ours: Option<&str>| id.is_null() || id.as_str() == ours;
        if !is_ours(&params["sessionId"], self.name.as_deref()) {
            return;
        }
        let running = if let State::Running(turn) = &self.state { Some(turn.as_str()) } else { None };
        let is_current = running.is_some() && is_ours(&params["turnId"], running);
        match method {
            // Nothing was seen of the plan yet.
            "usage/changed" if params["observedAtMs"] == 0 => {}
            "usage/changed" => out.event(Event::Limits(account::limits(params))),
            "session/modelChanged" => self.model = text(&params["modelId"]),
            "session/approvalModeChanged" => self.mode = text(&params["mode"]),
            "session/contextUsage" => {
                self.window = params["windowTokens"].as_u64();
                let tokens = params["usedTokens"].as_u64().unwrap_or_default();
                out.event(Event::Context { tokens, window: self.window });
            }
            "session/closed" => {
                let message = format!("Muse closed the conversation: {}", text(&params["reason"]));
                let is_idle = matches!(self.state, State::Ready | State::Shut);
                self.state = State::Shut;
                if !is_idle {
                    self.end(Outcome::Failed { why: Failure::Other, message }, out);
                }
            }
            "turn/started" => self.started(text(&params["turnId"])),
            "item/started" | "item/updated" | "item/completed" if params["item"]["kind"] == "compaction" => {
                self.compaction(&params["item"], out);
            }
            _ if running.is_none() => {}
            // A subagent asks in the name of a turn of its own.
            "approval/requested" | "approval/updated" => self.approval(method, params, out),
            "approval/resolved" => self.resolved(&params["approvalId"], out),
            "userInput/requested" => self.questions(params, out),
            "userInput/settled" => self.resolved(&params["userInputId"], out),
            _ if !is_current => {}
            "turn/completed" => self.completed(params, out),
            "turn/retryScheduled" | "turn/modelRetryScheduled" => {
                let detail = params["reason"].as_str().or(params["errorKind"].as_str()).map(String::from);
                out.event(Event::Progress { phase: Phase::Retrying, detail });
            }
            "session/tokenUsage" => self.usage(params, out),
            "session/todoListChanged" => out.event(Event::Tasks(items::tasks(&params["items"]))),
            _ => self.item(method, params, out),
        }
    }

    /// One that Muse starts by itself is not what the person waits for.
    fn started(&mut self, turn: String) {
        let goes_on = self.turn.added.iter().any(|added| added.order == turn);
        if self.state != State::Starting || !goes_on && turn != self.turn.order {
            return;
        }
        if goes_on {
            // It has all that Muse took until then.
            self.turn.added.retain(|added| !added.is_taken && added.order != turn);
        }
        (self.state, self.turn.end) = (State::Running(turn), None);
    }

    fn completed(&mut self, params: &Value, out: &mut Out) {
        let end = match params["terminal"].as_str() {
            Some("completed") => Outcome::Done,
            Some("cancelled") => Outcome::Stopped,
            _ => account::failed(&params["error"], &text(&params["reason"])),
        };
        if end == Outcome::Done {
            let point = params["turnId"].as_str().map(String::from);
            out.event(Event::Session { id: self.name.clone().unwrap_or_default(), resume_at: point });
        }
        if self.turn.added.is_empty() {
            return self.over(end, out);
        }
        if end == Outcome::Stopped {
            self.waiting.insert(0, Command::Interrupt);
        }
        (self.state, self.turn.end) = (State::Starting, Some(end));
    }

    /// The turn is over, and the conversation is there for another.
    fn over(&mut self, outcome: Outcome, out: &mut Out) {
        self.state = State::Ready;
        self.end(outcome, out);
    }

    /// There is no conversation until the next prompt.
    fn shut(&mut self, outcome: Outcome, out: &mut Out) {
        self.state = State::Shut;
        self.end(outcome, out);
    }

    fn end(&mut self, outcome: Outcome, out: &mut Out) {
        let added = take(&mut self.turn).added.into_iter().map(|added| Command::Steer(added.prompt));
        for command in added.chain(take(&mut self.waiting)) {
            if let Command::Steer(prompt) = command {
                out.untold(&prompt);
            }
        }
        out.event(Event::Done(outcome));
    }

    /// The summary is made, or will not be. The person may no longer wait for it.
    fn compacted(&mut self, outcome: Outcome, shown: Option<Part>, out: &mut Out) {
        self.state = State::Ready;
        if self.turn.is_compaction {
            out.events.extend(shown.map(|part| Event::Part(Box::new(PartEvent(part)))));
            self.end(outcome, out);
        }
    }
}

impl Codec for Muse {
    fn line(&mut self, line: &str, out: &mut Out) {
        match self.rpc.read(line) {
            Some(Message::Notice { method, params }) => self.notice(&method, &params, out),
            // What it asks comes as a notice too, and is answered by an order.
            Some(Message::Request { id, method, .. }) => {
                rpc::refuse(out, &id, -32601, &format!("boite does not implement {method}"));
            }
            Some(Message::Answer { to, result }) => self.answer(to, result, out),
            None => {}
        }
        self.go_on(out);
    }

    fn command(&mut self, command: Command, out: &mut Out) {
        match command {
            Command::Answer { ask, reply } => self.reply(&ask, reply, out),
            // Muse has not even heard of the turn.
            Command::Interrupt if self.waiting.iter().any(starts) => self.end(Outcome::Stopped, out),
            command => self.waiting.push(command),
        }
        self.go_on(out);
    }

    /// The next prompt changes what can be. What it may touch is a matter of how it was started.
    fn adapt(&mut self, from: &Session, to: &Session, _: &mut Out) -> bool {
        let Session { model, effort, permission_mode, .. } = to.clone();
        let is_near = Session { model, effort, permission_mode, ..from.clone() } == *to;
        self.session = Session { resume_at: self.session.resume_at.take(), ..to.clone() };
        is_near && posture(from.permission_mode).1 == posture(to.permission_mode).1
    }

    fn steers(&self) -> bool {
        self.state != State::Compacting
    }

    fn save(&self) -> Value {
        json!(self)
    }
}

/// Whether it is what a turn starts with.
fn starts(command: &Command) -> bool {
    match command {
        Command::Prompt(_) | Command::Compact => true,
        Command::Steer(_) | Command::Interrupt | Command::Answer { .. } => false,
    }
}

fn input(prompt: Prompt) -> Vec<Value> {
    let (text, images) = prompt.split();
    let text = Some(text).filter(|text| !text.is_empty()).map(|text| json!({ "type": "text", "text": text }));
    let image = |(mime_type, data)| json!({ "type": "image", "base64Data": data, "mediaType": mime_type });
    text.into_iter().chain(images.into_iter().map(image)).collect()
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().into()
}

#[cfg(test)]
mod tests;
