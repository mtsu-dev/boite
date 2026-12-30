//! Muse Code, as `muse serve` speaks: JSON-RPC, one conversation a process.
//!
//! Boite names every order it gives, and a turn has the name of the order that started it. Words added to a turn that
//! ends before Muse read them start another one by themselves. For Boite, the turn goes on.

mod account;
mod asks;
mod catalog;
mod drawn;
mod items;
mod launch;
mod notices;
mod orders;
pub mod protected;

use crate::{
    Codec, Command, Event, Failure, Out, Outcome, Prompt, Session,
    read::{string, text},
    rpc::{self, Fault, Message, Rpc},
    uuid,
    writing::Writing,
    written,
};
use api::{messages::Part, turns::Usage};
use asks::Wait;
use drawn::Drawn;
use items::Kind;
pub use launch::launch;
use launch::posture;
use orders::starts;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json, value::RawValue};
use std::{collections::BTreeMap, mem::take, time::Duration};

/// The one version of its protocol that this speaks.
const SPOKEN: u64 = 1;
/// How long it has to answer each thing it is asked before its first turn.
const OPENS: Duration = Duration::from_secs(90);
/// Whose models Muse is asked for.
const MAKER: &str = "meta";

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Muse {
    rpc: Rpc<Asked>,
    session: Session,
    /// The folder Muse keeps its catalogs in.
    home: String,
    /// Muse's own name for the conversation.
    name: Option<String>,
    state: State,
    /// What opens the conversation, by the order that Muse has yet to answer.
    step: String,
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
    /// When what it last said of the plan was seen. It can say an older thing again.
    seen: u64,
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
    /// Muse starts and opens the conversation.
    #[default]
    Opening,
    /// It could not, or closed it since. The next prompt goes to another process.
    Shut,
    /// It changes something of the conversation, which the next turn waits for.
    Changing,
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
    writing: Writing,
    /// What was added, until Muse shows that it read it.
    added: Vec<Added>,
    /// How it ended, if Muse does not go on with what was added.
    end: Option<Outcome>,
    /// The person asked for a summary, and waits for it.
    is_compaction: bool,
    /// Whether it was asked for this approval mode, and for this model. It is asked once a turn, and may not take it.
    tried: (bool, bool),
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
        let (session, name, step) = (session.clone(), session.resume.clone(), "initialize".into());
        let mut muse = Self { session, name, step, ..Self::default() };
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
                    if let (Some(_), Err(message)) = (&self.session.protected, protected::admit(&told)) {
                        return self.shut(Outcome::Failed { why: Failure::Other, message }, out);
                    }
                    self.home = text(&told["museHome"]);
                    rpc::notify(out, "initialized", json!({}));
                    if self.session.look {
                        self.state = State::Shut;
                        self.rpc.ask(out, "model/list", json!({}), Asked::Models);
                    } else {
                        self.enter(out);
                    }
                }
                other => {
                    let other = other.map_or("unknown".into(), |version| version.to_string());
                    let message = format!(
                        "The Muse host speaks MSP envelope version {other}, and Boite version {SPOKEN}. Update Muse \
                         Code or Boite."
                    );
                    self.shut(Outcome::Failed { why: Failure::Other, message }, out);
                }
            },
            (Asked::Models, Ok(listed)) => {
                let efforts = match &*self.home {
                    home if !home.is_empty() && listed["source"] == "providerCatalog" => {
                        catalog::efforts(home, &listed["profileId"])
                    }
                    _ => BTreeMap::new(),
                };
                out.event(Event::Models(account::models(&listed, &efforts)));
            }
            (Asked::Open, Ok(told)) => {
                let opened = &told["session"];
                let id = text(&opened["sessionId"]);
                (self.model, self.mode) = (text(&opened["modelId"]), text(&opened["approvalMode"]["mode"]));
                let mode = posture(self.session.permission_mode).0;
                let held = self.session.protected.as_ref().map(|_| protected::confirm(&self.session, opened, mode));
                if let Some(Err(message)) = held {
                    return self.shut(Outcome::Failed { why: Failure::Other, message }, out);
                }
                (self.state, self.name, self.session.resume_at) = (State::Ready, Some(id.clone()), None);
                out.event(Event::Session { id, resume_at: None });
                self.rpc.ask(out, "model/list", json!({}), Asked::Models);
            }
            (Asked::Mode(mode), Ok(told)) => {
                (self.mode, self.state) = (string(&told["effectiveMode"]["mode"]).unwrap_or(mode), State::Ready);
            }
            (Asked::Model(model), Ok(told)) => {
                self.state = State::Ready;
                if told["status"].is_null() || told["status"] == "accepted" {
                    self.model = model;
                }
            }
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
            (Asked::Models, Err(fault)) if self.session.look => self.shut(account::refused(&fault), out),
            (Asked::Mode(_) | Asked::Model(_) | Asked::Turn, Err(fault)) => match account::refused(&fault) {
                lost @ Outcome::Failed { why: Failure::Lost, .. } => self.shut(lost, out),
                refused => self.over(refused, out),
            },
            (Asked::Models, Err(_))
            | (Asked::Turn | Asked::Compact | Asked::Answers(_), Ok(_))
            | (Asked::Nothing, _) => {}
        }
    }

    /// The turn is over, and the conversation is there for another.
    fn over(&mut self, outcome: Outcome, out: &mut Out) {
        self.state = State::Ready;
        // One of Muse's own. The turn the core has is that of the prompt that waits for its end.
        if self.waiting.iter().any(starts) {
            self.turn = Turn::default();
            return;
        }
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
            out.events.extend(shown.map(Event::part));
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
            // The core ends the process.
            Command::Interrupt if !self.hears() => {}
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

    /// Until it has a conversation, nothing but its end stops it.
    fn hears(&self) -> bool {
        self.state != State::Opening
    }

    fn says_taken(&self) -> bool {
        true
    }

    fn steers(&self) -> bool {
        self.state != State::Compacting
    }

    fn is_spent(&self) -> bool {
        self.state == State::Shut
    }

    fn may_have_unseen_work(&self) -> bool {
        true
    }

    fn unanswered(&self) -> Option<(String, Duration)> {
        (self.state == State::Opening).then(|| (format!("the muse host did not answer {}", self.step), OPENS))
    }

    fn save(&self) -> Box<RawValue> {
        written(self)
    }
}

#[cfg(test)]
mod tests;
