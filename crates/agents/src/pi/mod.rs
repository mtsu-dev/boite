//! pi, in its RPC mode: an object a line, orders one way, what they came to and what happens the other.
//!
//! An order comes back with its number. A prompt that comes back is only taken: the run is over once pi says that it
//! settled. An extension of the person can take a prompt for itself, and then there is no run at all.

pub mod args;
mod asks;
mod events;
pub mod file;
mod launch;
pub mod models;
pub(crate) mod protected;
mod turns;

use crate::{
    Codec, Command, Event, Out, Prompt, Session,
    read::{list, string, text, words},
    written,
};
use api::{
    threads::{self, PermissionMode},
    turns::Usage,
};
use asks::Dialog;
use events::Call;
pub use launch::launch;
pub use models::lacks_model;
use models::{Pair, UNLISTED};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json, value::RawValue};
use std::{
    collections::{BTreeMap, VecDeque},
    time::Duration,
};
use turns::failed;

/// How long pi has to start with all its extensions, to do what comes before a prompt, and to count after a run.
const STARTS: Duration = Duration::from_secs(60);
const ANSWERS: Duration = Duration::from_secs(20);
const COUNTS: Duration = Duration::from_secs(5);

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Pi {
    session: Session,
    sent: u64,
    asked: BTreeMap<String, Asked>,
    state: State,
    /// What pi has not been told yet, in order.
    waiting: Vec<Command>,
    turn: Turn,
    /// The model it runs, as it describes it, and how hard that thinks.
    model: Value,
    level: Option<String>,
    /// How hard it thinks when Boite asks for nothing: its settings say, or an extension.
    own: Option<String>,
    /// The model it was last told to run: its name for Boite, and the pair pi takes that for.
    on: (Option<String>, Option<Pair>),
    /// The level its arguments name. pi leaves it for another when it is told to run another model.
    launched: Option<String>,
    /// All it can run. A core that restarted does not know it any more.
    #[serde(skip)]
    listed: Vec<Pair>,
    /// The agents that work beside the conversation, and what each is for.
    beside: BTreeMap<String, String>,
    /// What [holds it in](protected) said that it is there.
    #[serde(default)]
    is_held: bool,
}

/// What an order was for.
#[derive(Clone, Debug, Serialize, Deserialize)]
enum Asked {
    Commands,
    /// How it starts, and what it runs then.
    Opened,
    Models,
    Model(Pair),
    /// What it runs now.
    Seen,
    Level(String),
    /// The same for a turn that runs, and whether that is its own again.
    Tuned(String, bool),
    Prompt,
    /// Whether a run goes on.
    Idle,
    Steer(Prompt),
    /// Nothing that was added is left to work on.
    Cleared,
    Aborted,
    Compact,
    Stats,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
enum State {
    /// pi starts, or changes something before a prompt.
    #[default]
    Opening,
    /// It could not. The next prompt has it try again.
    Shut,
    Ready,
    /// It has a prompt, and did not say yet that it takes it.
    Starting,
    Running,
    Compacting,
    /// The turn is over, and it counts what is in the window.
    Counting,
}

/// What only matters until the turn is over.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Turn {
    used: Usage,
    /// The last answer failed. pi may try again by itself.
    error: Option<String>,
    calls: BTreeMap<String, Call>,
    dialogs: BTreeMap<String, Dialog>,
    is_stopped: bool,
    /// The run is over, and pi did not even say that it takes the prompt.
    is_settled: bool,
    /// Something was added to it.
    is_steered: bool,
    /// pi has read the prompt itself, which it tells of as it does of what is added.
    #[serde(default)]
    is_read: bool,
    /// What was added and pi has yet to read, by its mark and in its words, the oldest first.
    #[serde(default)]
    added: VecDeque<(i64, String)>,
    /// What it runs was looked at, for a prompt with images.
    is_seen: bool,
    /// The next answer says how much a summary left.
    is_shorter: bool,
}

impl Pi {
    pub fn open(session: &Session, out: &mut Out) -> Self {
        let mut pi = Self { session: session.clone(), ..Self::default() };
        // The last process made a summary that no request has shown the size of.
        pi.turn.is_shorter = session.measured.as_ref().is_some_and(|context| context.pending == Some(true));
        if !session.bare {
            pi.order("get_commands", json!({}), Asked::Commands, out);
        }
        pi.order("get_state", json!({}), Asked::Opened, out);
        pi
    }

    fn order(&mut self, kind: &str, params: Value, to: Asked, out: &mut Out) {
        self.sent += 1;
        let id = format!("boite-{}", self.sent);
        let mut order = params;
        (order["id"], order["type"]) = (json!(id), json!(kind));
        self.asked.insert(id, to);
        out.send(&order);
    }

    fn answer(&mut self, to: Asked, result: Result<Value, String>, out: &mut Out) {
        match (to, result) {
            (Asked::Commands, Ok(told)) => out.event(Event::Commands(commands(&told["commands"]))),
            (Asked::Opened, Ok(told)) => self.opened(&told, out),
            (Asked::Models, Ok(told)) => self.listed(&told["models"], out),
            (Asked::Model(pair), Ok(told)) => {
                self.model = told;
                (self.model["provider"], self.model["id"]) = (json!(pair.provider), json!(pair.id));
                self.on = (self.session.model.clone(), Some(pair));
                self.order("get_state", json!({}), Asked::Seen, out);
            }
            (Asked::Seen, Ok(told)) => {
                self.sees(&told);
                self.own = self.launched.take().or(self.own.take());
                (self.state, self.turn.is_seen) = (State::Ready, true);
            }
            (Asked::Level(level), Ok(_)) => {
                self.level = Some(models::bounded(&self.model, &level));
                self.state = State::Ready;
            }
            (Asked::Tuned(level, is_own), Ok(_)) => {
                self.level = Some(models::bounded(&self.model, &level));
                match self.own.clone().filter(|own| is_own && *own != level) {
                    // An extension picked another meanwhile, which this one took the place of.
                    Some(own) => self.tunes(own, true, out),
                    None => out.event(Event::Effort((!is_own).then_some(level))),
                }
            }
            (Asked::Prompt, Ok(told)) => {
                self.state = State::Running;
                if self.turn.is_settled || told["disposition"] == "handled" {
                    self.settle(out);
                } else if !self.turn.is_stopped {
                    self.order("get_state", json!({}), Asked::Idle, out);
                }
            }
            (Asked::Idle, Ok(told)) if told["isStreaming"] != true && self.state == State::Running => self.settle(out),
            // Nothing is told while pi still has the prompt: it would take it for the one of the next turn.
            (Asked::Aborted, Ok(_)) => self.order("get_state", json!({}), Asked::Idle, out),
            (Asked::Cleared, Ok(_)) => self.order("abort", json!({}), Asked::Aborted, out),
            (Asked::Steer(prompt), Err(_)) => {
                self.turn.added.retain(|(mark, _)| Some(*mark) != prompt.added);
                out.untold(&prompt);
            }
            // An extension did what it says, and pi reads nothing.
            (Asked::Steer(prompt), Ok(told)) if told["disposition"] == "handled" => {
                self.turn.added.retain(|(mark, _)| Some(*mark) != prompt.added);
                prompt.added.into_iter().for_each(|mark| out.event(Event::Taken(mark)));
            }
            (Asked::Compact, told) => self.compacted(told, out),
            (Asked::Stats, told) => self.counted(&told.unwrap_or_default(), out),
            (Asked::Opened | Asked::Models | Asked::Model(_) | Asked::Seen | Asked::Level(_), Err(message)) => {
                self.shut(message, out);
            }
            (Asked::Prompt, Err(message)) => self.end(failed(message), out),
            // One that cannot stop is ended.
            (Asked::Commands | Asked::Tuned(..) | Asked::Idle | Asked::Cleared | Asked::Aborted, Err(_))
            | (Asked::Idle | Asked::Steer(_), Ok(_)) => {}
        }
    }

    /// pi runs. A conversation on a model of its own waits until it is known to be the right one.
    fn opened(&mut self, told: &Value, out: &mut Out) {
        if self.session.protected.is_some() && !self.is_held {
            let why = "execution.extension: native protection extension did not initialize; no unprotected fallback";
            return self.shut(why.into(), out);
        }
        self.sees(told);
        let is_kept = self.session.kept.is_some() && !self.session.bare;
        let given = self.session.resume.as_ref().or(self.session.name.as_ref());
        if let Some(id) = string(&told["sessionId"]).or(given.cloned()).filter(|_| is_kept) {
            out.event(Event::Session { id, resume_at: None });
        }
        let is_probe = self.session.kept.is_none() && !self.session.bare;
        if is_probe || self.session.asked_model().is_some() || self.session.instead.is_some() {
            self.order("get_available_models", json!({}), Asked::Models, out);
        } else {
            (self.state, self.launched) = (State::Ready, None);
        }
    }

    fn sees(&mut self, told: &Value) {
        if told["model"].is_object() {
            self.model = told["model"].clone();
        }
        self.thinks(string(&told["thinkingLevel"]));
    }

    /// All it can run. pi takes a name it does not know for a new model like one it has, with what that one can do: a
    /// conversation on it is refused.
    fn listed(&mut self, listed: &Value, out: &mut Out) {
        let pairs: Vec<Pair> = list(listed).filter_map(Pair::of).collect();
        self.listed.clone_from(&pairs);
        let runs = Pair::of(&self.model);
        let name = runs.as_ref().map_or("no model".into(), Pair::name);
        if let Some(why) = self.session.instead.as_ref().filter(|_| !runs.is_some_and(|runs| pairs.contains(&runs))) {
            let own = format!("pi's own model ({name}) is not one it lists either: refresh the models list");
            return self.shut(format!("{why}; {own}"), out);
        }
        let Some(asked) = self.session.asked_model().map(String::from) else {
            out.event(Event::Models(models::models(listed, &self.model, self.level.as_deref())));
            self.state = State::Ready;
            return;
        };
        let named = self.session.vendor.as_deref().and_then(|vendor| Pair::served(vendor, &asked));
        if let Some(pair) = named.as_ref().filter(|pair| !pairs.contains(pair)) {
            let started = if pair.is(&self.model) { String::new() } else { format!("started on {name} and ") };
            let message = format!(
                "pi {started}{UNLISTED} {}: its models changed or its provider is no longer signed in; refresh the \
                 models list",
                pair.name()
            );
            return self.shut(message, out);
        }
        match named.or_else(|| Pair::listed(&pairs, &asked)).filter(|pair| !pair.is(&self.model)) {
            Some(pair) => self.runs(pair, out),
            None => {
                self.on = (self.session.model.clone(), Pair::of(&self.model));
                (self.state, self.launched) = (State::Ready, None);
            }
        }
    }

    fn runs(&mut self, pair: Pair, out: &mut Out) {
        self.state = State::Opening;
        self.order("set_model", json!(pair), Asked::Model(pair.clone()), out);
    }
}

impl Codec for Pi {
    fn line(&mut self, line: &str, out: &mut Out) {
        let Ok(told) = api::json::read::<Value>(line) else { return };
        if told["type"] == "response" {
            let Some(to) = self.asked.remove(words(&told["id"])) else { return };
            let refused = || string(&told["error"]).unwrap_or(format!("pi refused {}", words(&told["command"])));
            let result = if told["success"] == true { Ok(told["data"].clone()) } else { Err(refused()) };
            self.answer(to, result, out);
        } else {
            self.event(&told, out);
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

    /// pi changes model and effort as it runs, but knows its own model only as it starts. It enforces no permission mode.
    fn adapt(&mut self, from: &Session, to: &Session, _: &mut Out) -> bool {
        let Session { model, vendor, effort, speed, permission_mode, .. } = to.clone();
        let is_near = Session { model, vendor, effort, speed, permission_mode, ..from.clone() } == *to;
        let is_own = |session: &Session| session.asked_model().is_none();
        let is_same = (&to.model, &to.vendor) == (&from.model, &from.vendor);
        let is_known = is_same || Pair::is_listed(&self.listed, to);
        let is_level_known = to.effort.is_some() || from.effort.is_none() || self.knows_own();
        if to.vendor != from.vendor {
            self.on.0 = None;
        }
        self.session = to.clone();
        is_near && is_own(from) == is_own(to) && is_known && is_level_known
    }

    /// It reads its level before each request, and a prompt it has yet to be told takes the one of the session.
    fn retune(&mut self, from: &Session, to: &Session, out: &mut Out) {
        let effort = to.effort.clone();
        if effort == from.effort || effort.is_none() && !self.knows_own() {
            return;
        }
        self.session.effort = effort.clone();
        match (self.state, effort.clone().or(self.own.clone())) {
            (State::Starting | State::Running, Some(level)) => self.tunes(level, effort.is_none(), out),
            (State::Compacting | State::Counting, _) => {}
            _ => out.event(Event::Begins(effort)),
        }
    }

    fn allow(&mut self, mode: PermissionMode, _: &mut Out) -> bool {
        self.session.permission_mode = mode;
        true
    }

    /// Nothing stops a summary.
    fn hears(&self) -> bool {
        self.state != State::Compacting
    }

    fn says_taken(&self) -> bool {
        true
    }

    /// A run that is over or was told to stop hears nothing more.
    fn steers(&self) -> bool {
        !matches!(self.state, State::Compacting | State::Counting) && !self.turn.is_stopped
    }

    /// Another one may have models that this one read too early to know.
    fn is_spent(&self) -> bool {
        self.state == State::Shut
    }

    fn unanswered(&self) -> Option<(String, Duration)> {
        match self.state {
            State::Opening => self.asked.values().find_map(|asked| {
                let (order, within) = match asked {
                    Asked::Opened => ("get_state", STARTS),
                    Asked::Seen => ("get_state", ANSWERS),
                    Asked::Models => ("get_available_models", ANSWERS),
                    Asked::Model(_) => ("set_model", ANSWERS),
                    Asked::Level(_) => ("set_thinking_level", ANSWERS),
                    _ => return None,
                };
                Some((format!("pi did not answer {order}"), within))
            }),
            State::Counting => Some(("pi did not count what is in the window".into(), COUNTS)),
            State::Starting | State::Running => {
                self.brief().map(|(dialog, within)| (format!("nobody answered {dialog}"), within))
            }
            State::Shut | State::Ready | State::Compacting => None,
        }
    }

    fn late(&mut self, out: &mut Out) -> bool {
        match self.state {
            State::Counting => {
                let outcome = self.outcome();
                self.end(outcome, out);
                self.go_on(out);
                true
            }
            State::Starting | State::Running => {
                if let Some(dialog) = self.brief().map(|(dialog, _)| dialog.clone()) {
                    self.turn.dialogs.remove(&dialog);
                    out.event(Event::Withdraw(dialog));
                }
                true
            }
            State::Opening | State::Shut | State::Ready | State::Compacting => false,
        }
    }

    /// What a call that runs was to leave running.
    fn lost(&self) -> Vec<String> {
        self.turn.calls.values().filter_map(Call::beside).collect()
    }

    fn save(&self) -> Box<RawValue> {
        written(self)
    }
}

fn commands(listed: &Value) -> Vec<threads::Command> {
    let named = list(listed).filter(|command| !words(&command["name"]).is_empty());
    let command = |told: &Value| threads::Command {
        name: text(&told["name"]),
        description: string(&told["description"]),
        hint: None,
    };
    named.map(command).collect()
}

#[cfg(test)]
mod tests;
