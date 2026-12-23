//! The Agent Client Protocol (agentclientprotocol.com), which OpenCode, Antigravity, Grok, Hermes and Vibe speak.
//!
//! A conversation is [opened](opening), then each prompt first sets what it wants changed of the model, the effort and the
//! mode, one request at a time, and is [sent](prompting) last. What only one agent does is in [`Agent`].

mod agent;
mod antigravity;
mod calls;
mod controls;
mod meter;
mod opening;
mod prompting;
mod summing;
#[cfg(test)]
mod tests;
mod updates;
mod work;

use crate::{
    Codec, Command, Event, Launch, Look, Out, Outcome, Prompt, Seen, Session,
    rpc::{Fault, Message, Rpc, notify, refuse},
};
use agent::Agent;
use antigravity::output::Output;
pub use antigravity::{failure::moment, models::split as leveled};
use api::{logs::Level, providers::Model, threads};
use calls::{Asking, Cards};
use controls::{Control, Controls, Set};
use meter::Meter;
use prompting::Ending;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    mem::take,
    time::Duration,
};
use work::Work;

/// What each answer of the agent is for.
#[derive(Debug, Serialize, Deserialize)]
enum Asked {
    Introduction,
    Conversation,
    /// Another conversation, which only says what the agent offers.
    Example,
    /// The end of a conversation that nobody goes on with, and the models to tell of once it is gone.
    Removal(Vec<Model>),
    Set(Set),
    Prompt,
    /// The same while a prompt runs.
    Meanwhile(Set),
    /// Words added to the prompt that runs. They come back if it does not take them.
    Steer(Prompt),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum State {
    /// No conversation is open. The next prompt opens one.
    Closed,
    /// The conversation opens. What the agent says of one it knows was said before.
    #[default]
    Opening,
    /// It is open, and has a control to change before a prompt can go.
    Preparing,
    Ready,
    Answering,
    /// It was asked to stop where it is, for a message that waits.
    Yielding,
    /// The person stopped the prompt, and the agent has not said yet that it did.
    Stopping,
}

/// What stands between a prompt and the agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Step {
    /// To learn what the conversation does not say.
    Learn,
    Set(Control),
    /// To say which models there are.
    Tell,
}

const CONTROLS: [Step; 4] =
    [Step::Learn, Step::Set(Control::Model), Step::Set(Control::Effort), Step::Set(Control::Mode)];

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Acp {
    rpc: Rpc<Asked>,
    agent: Agent,
    /// What it answered to `initialize`.
    about: Value,
    /// What is wanted. `resume` is the conversation that is open.
    session: Session,
    state: State,
    controls: Controls,
    todo: Vec<Step>,
    /// What to ask again in a while.
    again: Option<(Set, Duration)>,
    /// It was asked once what the conversation did not say.
    learned: bool,
    /// The conversation was there before this process.
    resumed: bool,
    /// Which conversation this is was not said yet.
    unnamed: bool,
    /// What the agent has not been given yet: a prompt, or words it cannot be given while it answers.
    waiting: Vec<Prompt>,
    asks: BTreeMap<String, Asking>,
    /// The calls it was allowed, and says nothing of yet.
    permitted: BTreeSet<String>,
    cards: Cards,
    work: Work,
    /// The calls whose agents may work on after the prompt.
    launches: BTreeSet<String>,
    meter: Meter,
    /// This turn is only there to sum up the conversation.
    compacts: bool,
    /// What it said so far of the conversation, when it was asked in words to sum it up.
    summary: Option<String>,
    /// Why the turn fails, however its prompt ends.
    failed: Option<String>,
    /// The message whose text was the last thing it said.
    message: Option<String>,
    output: Output,
    /// How the prompt ended, while what the agent wrote down of it is looked up.
    ending: Ending,
    /// The effort it was asked for in the middle of a prompt, and did not answer yet.
    changing: Option<String>,
    /// It refused what it was told in the middle of a prompt.
    deaf: bool,
    worn: bool,
}

/// Who Boite says it is to an agent with these quirks.
pub fn client(quirks: &[String]) -> Value {
    Agent::of(&Session { quirks: quirks.into(), ..Session::default() }).client()
}

pub fn launch(session: &Session) -> Launch {
    Launch { program: session.program.clone(), args: Agent::of(session).args(session), env: vec![] }
}

impl Acp {
    pub fn open(session: &Session, out: &mut Out) -> Self {
        let agent = Agent::of(session);
        let controls = Controls::new(&session.known);
        let session = Session { known: Value::Null, ..session.clone() };
        let mut acp = Self { agent, session, controls, ..Self::default() };
        let hello = json!({ "protocolVersion": 1, "clientCapabilities": {}, "clientInfo": agent.client() });
        acp.rpc.ask(out, "initialize", hello, Asked::Introduction);
        acp
    }

    fn ask(&mut self, method: &str, mut params: Value, to: Asked, out: &mut Out) {
        params["sessionId"] = json!(self.session.resume);
        self.rpc.ask(out, method, params, to);
    }

    fn can(&self, what: &str) -> bool {
        let told = self.about["agentCapabilities"].pointer(what);
        told.is_some_and(|told| !told.is_null() && *told != false)
    }

    fn answered(&mut self, to: Asked, result: Result<Value, Fault>, out: &mut Out) {
        match (to, result) {
            (Asked::Introduction, Ok(about)) => {
                self.agent = self.agent.met(&about["agentInfo"]);
                self.about = about;
                self.enter(out);
            }
            (Asked::Introduction, Err(fault)) => self.stays_closed(prompting::failure(&fault), out),
            (Asked::Conversation, told) => self.opened(told, out),
            (Asked::Example, told) => {
                match told {
                    Ok(told) => self.learns(&told, out),
                    Err(fault) => {
                        let (name, why) = (&self.session.name, prompting::reason(&fault));
                        let text = format!("acp: {name} refused the session that reads its own model: {why}");
                        out.event(Event::Log(Level::Warn, text));
                    }
                }
                self.advance(out);
            }
            (Asked::Removal(models), _) => {
                if !models.is_empty() || self.session.look {
                    out.event(Event::Models(models));
                }
            }
            (Asked::Set(set), told) => self.set(set, told, out),
            // Nothing waits for it, and what it refuses is asked again before the next prompt.
            (Asked::Meanwhile(set), told) => {
                let took = told.is_ok() && set.control == Control::Effort;
                self.controls.answered(set, told, &self.session, self.agent);
                self.controls.tell(out);
                if took && self.changing.take().is_some() {
                    out.event(Event::Adapted);
                }
            }
            (Asked::Prompt, Ok(told)) => self.prompted(told, out),
            (Asked::Prompt, Err(fault)) => self.unanswered(&fault, out),
            (Asked::Steer(_), Ok(told)) if told["outcome"] != "promptRequired" => {}
            (Asked::Steer(prompt), told) => {
                if let Err(fault) = told {
                    // An older Grok has no way to hear it. It is not asked again.
                    self.deaf |= self.agent == Agent::Grok;
                    let (name, why) = (&self.session.name, prompting::reason(&fault));
                    let text = format!("acp: {name} takes no words before the end of its answer: {why}");
                    out.event(Event::Log(Level::Warn, text));
                }
                self.waiting.push(prompt);
            }
        }
    }

    fn interrupt(&mut self, out: &mut Out) {
        take(&mut self.asks).values().for_each(|ask| calls::decide(&ask.id, Value::Null, out));
        if self.ending.holds() {
            // Only the end of the process stops what it waits for.
            self.worn = true;
            self.finish(Outcome::Stopped, out);
        } else if self.state == State::Answering {
            self.cancel(State::Stopping, out);
        } else if self.state > State::Answering {
            self.state = State::Stopping;
        } else {
            if self.again.take().is_some() {
                self.state = State::Ready;
            }
            self.finish(Outcome::Stopped, out);
        }
    }

    /// Changes a control while the agent answers. Says whether it can, and whether it is so already.
    fn sets(&mut self, control: Control, wanted: &Session, out: &mut Out) -> Option<bool> {
        let set = self.controls.meanwhile(control, wanted, self.agent);
        self.controls.tell(out);
        let set = set?;
        let is_so = set.is_none();
        if let Some(set) = set {
            let (method, params) = set.request();
            self.ask(method, params, Asked::Meanwhile(set), out);
        }
        Some(is_so)
    }

    fn cancel(&mut self, state: State, out: &mut Out) {
        self.state = state;
        self.output.stopping = true;
        notify(out, "session/cancel", json!({ "sessionId": self.session.resume }));
    }
}

impl Codec for Acp {
    fn line(&mut self, line: &str, out: &mut Out) {
        let from = out.events.len();
        match self.rpc.read(line) {
            Some(Message::Notice { method, params }) if method == "session/update" => self.update(&params, out),
            Some(Message::Request { id, method, params }) if method == "session/request_permission" => {
                self.permission(id, &params, out);
            }
            Some(Message::Request { id, method, params }) if method == "_boite/question" => {
                self.question(id, &params, out);
            }
            Some(Message::Request { id, .. }) => refuse(out, &id, -32601, "Boite does not do this."),
            Some(Message::Notice { method, params }) if method == "$/cancel_request" => {
                self.withdraw(&params["requestId"], out);
            }
            Some(Message::Answer { to, result }) => self.answered(to, result, out),
            Some(Message::Notice { .. }) | None => {}
        }
        self.gather(from, out);
    }

    fn command(&mut self, command: Command, out: &mut Out) {
        match command {
            Command::Prompt(prompt) => {
                self.begin();
                self.waiting.push(prompt);
                if self.state == State::Closed {
                    self.enter(out);
                } else if self.state == State::Ready {
                    self.advance(out);
                }
            }
            Command::Compact => {
                let words = self.session.summary.clone();
                self.summary = words.as_ref().map(|_| String::new());
                let text = words.unwrap_or_else(|| "/compact".into());
                self.command(Command::Prompt(Prompt { text, ..Prompt::default() }), out);
                self.compacts = true;
            }
            Command::Steer(prompt) => {
                match self.agent.steer(&prompt).filter(|_| self.state == State::Answering && !self.deaf) {
                    Some((method, params)) => self.ask(method, params, Asked::Steer(prompt), out),
                    None => self.waiting.push(prompt),
                }
            }
            Command::Interrupt => self.interrupt(out),
            Command::Answer { ask, reply } => self.reply(&ask, reply, out),
        }
    }

    /// What the agent takes as an argument needs another process. The rest is set before the next prompt.
    fn adapt(&mut self, from: &Session, to: &Session, _: &mut Out) -> bool {
        let fixed = |session: &Session| Session {
            model: None,
            effort: None,
            speed: None,
            permission_mode: threads::PermissionMode::Default,
            instructions: String::new(),
            known: Value::Null,
            spent: None,
            summary: None,
            strict: false,
            // An agent that it started may still be there, unseen, and would go with this process.
            stamp: if self.launches.is_empty() { session.stamp.clone() } else { String::new() },
            ..session.clone()
        };
        let takes = launch(from) == launch(to) && fixed(from) == fixed(to);
        if takes {
            self.session = Session { resume: self.session.resume.take(), known: Value::Null, ..to.clone() };
        }
        takes
    }

    /// The effort and the permissions go the way they go before a prompt.
    fn adapt_now(&mut self, from: &Session, to: &Session, out: &mut Out) -> Session {
        let mut now = from.clone();
        if self.state != State::Answering || self.agent == Agent::Grok || from.strict {
            return now;
        }
        let effort = to.effort.clone().filter(|effort| !effort.is_empty() && to.effort != from.effort);
        // The turn is on it once the agent took it.
        if effort.is_some() && self.changing != effort {
            match self.sets(Control::Effort, to, out) {
                Some(true) => now.effort.clone_from(&effort),
                Some(false) => self.changing = effort,
                None => {}
            }
        }
        if to.permission_mode != from.permission_mode && self.sets(Control::Mode, to, out).is_some() {
            now.permission_mode = to.permission_mode;
        }
        self.session = Session { resume: self.session.resume.take(), known: Value::Null, ..now.clone() };
        now
    }

    fn steers(&self) -> bool {
        self.agent.steers() && !self.deaf
    }

    fn yields(&mut self, out: &mut Out) {
        let is_free = self.state == State::Answering
            && !self.steers()
            && self.asks.is_empty()
            && self.permitted.is_empty()
            && !self.output.is_suspect()
            && !self.meter.is_compacting()
            && !self.work.outlives()
            && self.launches.is_empty()
            && !self.ending.holds();
        if is_free {
            self.cancel(State::Yielding, out);
        }
    }

    fn is_worn(&self) -> bool {
        self.worn
    }

    fn waits(&self) -> Option<Duration> {
        self.again.as_ref().map(|(_, wait)| *wait).or_else(|| self.ending.waits())
    }

    fn woken(&mut self, out: &mut Out) {
        match self.again.take() {
            Some((set, _)) => self.request(set, out),
            None => self.ending.woken(),
        }
    }

    fn looks(&self) -> Option<Look> {
        self.look()
    }

    fn seen(&mut self, seen: Seen, out: &mut Out) {
        let from = out.events.len();
        self.saw(seen, out);
        self.gather(from, out);
    }

    fn save(&self) -> Value {
        json!(self)
    }
}
