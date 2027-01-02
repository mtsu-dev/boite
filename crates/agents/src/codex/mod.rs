//! Codex, as `codex app-server` speaks: JSON-RPC, one conversation a process.
//!
//! What Codex cannot take yet waits here: a prompt until the conversation is open, a stop or an addition until the
//! turn has its name.

mod account;
mod asks;
pub mod computer;
mod gauge;
mod hooks;
mod inside;
mod items;
mod limits;
mod opening;
mod orders;
mod past;
pub mod protected;
mod settings;
#[cfg(test)]
mod tests;

use crate::{
    Codec, Command, Event, Out, Outcome, Prompt, Session,
    read::{list, string, task, text},
    rpc::{self, Fault, Message, Rpc},
    writing::Writing,
    written,
};
use account::Counts;
use api::{
    providers::Model,
    threads::{PermissionMode, Phase},
};
use asks::Wait;
use gauge::Gauge;
use limits::Limit;
pub use limits::{is_whole, limits, next_reset};
use opening::Step;
pub use orders::SOUNDS;
pub use past::File;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json, value::RawValue};
pub use settings::launch;
use std::{
    collections::{BTreeMap, BTreeSet},
    mem::take,
    time::Duration,
};

/// What it tells beside its work, and which does not show that a turn goes on.
const ASIDE: [&str; 5] = [
    "account/rateLimits/updated",
    "hook/completed",
    "skills/changed",
    "thread/prediction/updated",
    "thread/tokenUsage/updated",
];

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Codex {
    rpc: Rpc<Asked>,
    /// It said something of the turn since the core last asked.
    #[serde(skip)]
    is_heard: bool,
    session: Session,
    /// Which `0.x` of Codex it is.
    release: u32,
    /// Codex's own name for the conversation.
    thread: Option<String>,
    state: State,
    /// What Codex has not been told yet, in order.
    waiting: Vec<Command>,
    turn: Turn,
    /// The commands that outlived their turn, by the id of their call.
    left: BTreeMap<String, String>,
    /// The agents it started that still work, and what each is for.
    agents: BTreeMap<String, String>,
    /// The file of each of its skills.
    skills: BTreeMap<String, String>,
    /// How often they were asked for, and which of these questions was answered last.
    skill_lists: (u32, u32),
    /// Where a command may write, as the person's own configuration has it.
    workspace: Value,
    /// The person's MCP servers, and whether each is on.
    servers: BTreeMap<String, bool>,
    /// The person chose how long Codex waits for the MCP servers.
    has_grace: bool,
    /// The permission mode is no longer the one the conversation was opened with.
    moved: bool,
    /// What the conversation has used, and what of it is in the window.
    total: Option<Counts>,
    gauge: Gauge,
    /// The last turn that ended, which may still be counted.
    ended: Option<String>,
    /// By the names that Codex gives them.
    limits: BTreeMap<String, Limit>,
    /// The models it listed so far, and those of them that listen to sounds.
    models: Vec<Model>,
    listeners: BTreeSet<String>,
    /// The one that answers where the conversation asks for none.
    served: Option<String>,
    /// OpenAI itself serves it.
    is_direct: bool,
    /// It does not change a turn that runs.
    is_fixed: bool,
    /// The turn after which it was asked what the person might say, or that it cannot tell.
    prediction: Prediction,
    /// What it has yet to do as it starts.
    step: Step,
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
enum Prediction {
    #[default]
    None,
    After(String),
    Never,
}

/// What a running turn is to go on with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum Change {
    Effort(String),
    Speed(Option<String>),
}

impl Change {
    fn done(self) -> Event {
        match self {
            Self::Effort(effort) => Event::Effort(Some(effort)),
            Self::Speed(speed) => Event::Speed(speed),
        }
    }
}

/// What an answer of Codex is for.
#[derive(Debug, Serialize, Deserialize)]
enum Asked {
    Hello,
    Config,
    Skills(u32),
    Hooks,
    Models,
    Open,
    /// The last turn of this copy of the conversation.
    Copied(String),
    Unarchive,
    Turn,
    /// Whether the turn takes what is added to it.
    Steer(Prompt),
    Tune(Vec<Change>),
    Prediction,
    /// Whatever it changes comes as a notice.
    Nothing,
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
enum State {
    /// Codex starts, or opens the conversation.
    #[default]
    Opening,
    /// It could not. The next prompt tries again.
    Shut,
    Ready,
    /// A turn was asked for, and has no name yet.
    Starting,
    Running(String),
}

/// What only matters until the turn is over.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Turn {
    used: Counts,
    writing: Writing,
    /// The last message that came word by word.
    spoken: String,
    /// The commands that run, by the id of their call.
    commands: BTreeMap<String, String>,
    /// The person asked for this turn to summarise the conversation.
    is_compaction: bool,
    /// It takes nothing more.
    is_deaf: bool,
    /// What Codex waits for, by the id of its card, with the id of its request.
    asks: BTreeMap<String, (Value, Wait)>,
    /// The answers to each request that asked several questions, by its id, until it has them all.
    answers: BTreeMap<String, BTreeMap<String, Value>>,
    /// The messages that are questions it does not wait for.
    asked: BTreeSet<String>,
    changes: Vec<Change>,
}

impl Codex {
    pub fn open(session: &Session, out: &mut Out) -> Self {
        let gauge = Gauge::open(session.measured.as_ref());
        let mut codex = Self { session: session.clone(), thread: session.resume.clone(), gauge, ..Self::default() };
        let hello = json!({
            "clientInfo": { "name": "boite", "title": null, "version": env!("CARGO_PKG_VERSION") },
            "capabilities": { "experimentalApi": true },
        });
        codex.rpc.ask(out, "initialize", hello, Asked::Hello);
        codex
    }

    fn answer(&mut self, to: Asked, result: Result<Value, Fault>, out: &mut Out) {
        match (to, result) {
            (Asked::Hello, Ok(hello)) => {
                self.release = settings::release(&hello);
                rpc::notify(out, "initialized", json!({}));
                if self.session.look {
                    // A conversation would start the servers of the person, for nothing.
                    (self.step, self.state) = (Step::Over, State::Shut);
                    return self.list_models(None, out);
                }
                self.rpc.ask(out, "config/read", json!({ "cwd": self.session.cwd }), Asked::Config);
                self.step = Step::Settings;
                self.list_models(None, out);
                self.list_skills(false, out);
                self.list_hooks(out);
            }
            // It took too long to say so.
            (Asked::Config, _) if self.step == Step::Over => {}
            (Asked::Config, Err(fault)) if self.session.bare => self.step = Step::Refused(fault.message),
            (Asked::Config, result) => {
                self.step = Step::Over;
                let config = &result.unwrap_or_default()["config"];
                self.workspace = config["sandbox_workspace_write"].clone();
                self.has_grace = !config["mcp_optional_startup_grace_ms"].is_null();
                let servers = config["mcp_servers"].as_object().into_iter().flatten();
                self.servers = servers.map(|(name, server)| (name.clone(), server["enabled"] != false)).collect();
                self.open_thread(out);
            }
            (Asked::Skills(which), listed) => self.skills_listed(which, listed.ok(), out),
            (Asked::Hooks, Ok(listed)) => Self::hooks_listed(&listed, out),
            (Asked::Models, Ok(listed)) => self.models_listed(&listed, out),
            (Asked::Open, Ok(opened)) => self.opened(&opened, out),
            (Asked::Copied(id), listed) => self.copied(id, &listed.unwrap_or_default(), out),
            (Asked::Open, Err(fault)) if fault.message.contains("codex unarchive") => {
                self.rpc.ask(out, "thread/unarchive", json!({ "threadId": self.thread }), Asked::Unarchive);
            }
            (Asked::Unarchive, Ok(_)) => self.open_thread(out),
            (Asked::Turn, Ok(started)) => self.started(&started["turn"]),
            // The turn ended meanwhile, or is one that takes nothing: a compaction.
            (Asked::Steer(prompt), Err(_)) => {
                self.turn.is_deaf = matches!(self.state, State::Running(_));
                out.untold(&prompt);
            }
            (Asked::Hello, Err(fault)) => self.step = Step::Refused(fault.message),
            (to @ (Asked::Open | Asked::Unarchive | Asked::Turn), Err(fault)) => {
                self.over(self.failed(&json!({ "message": fault.message })), out);
                self.state = if matches!(to, Asked::Turn) { State::Ready } else { State::Shut };
            }
            (Asked::Tune(changes), Ok(told)) if told["status"] == "applied" => {
                out.events.extend(changes.into_iter().map(Change::done));
            }
            // It would say the same every time.
            (Asked::Tune(_), Err(_)) => self.is_fixed = true,
            (Asked::Prediction, Err(_)) => self.prediction = Prediction::Never,
            (Asked::Models, Err(fault)) if self.session.look => {
                self.over(self.failed(&json!({ "message": fault.message })), out);
            }
            // The first page is better than none.
            (Asked::Models, Err(_)) => self.models_known(out),
            (Asked::Hooks, Err(_)) | (Asked::Steer(_) | Asked::Tune(_) | Asked::Prediction, Ok(_)) => {}
            (Asked::Nothing, _) => {}
        }
    }

    fn started(&mut self, turn: &Value) {
        if let (State::Starting, Some(id)) = (&self.state, turn["id"].as_str()) {
            self.gauge.turn(id);
            self.state = State::Running(id.into());
        }
    }

    fn notice(&mut self, method: &str, params: &Value, out: &mut Out) {
        let running = if let State::Running(turn) = &self.state { Some(turn.as_str()) } else { None };
        let is_ours = |id: &Value, ours: Option<&str>| id.is_null() || id.as_str() == ours;
        if !is_ours(&params["threadId"], self.thread.as_deref()) {
            return;
        }
        let is_current = running.is_some() && is_ours(&params["turnId"], running);
        self.is_heard |= is_current && !ASIDE.contains(&method);
        inside::keep(&mut self.agents, &params["item"]);
        match method {
            "account/rateLimits/updated" => self.limits(&params["rateLimits"], out),
            "thread/prediction/updated" => self.predicted(params, out),
            "skills/changed" => self.list_skills(true, out),
            // Codex says an old count again as it goes on with a conversation, and may leave out of which turn it was.
            "thread/tokenUsage/updated" => self.usage(params, is_current && !params["turnId"].is_null(), out),
            "turn/started" => self.started(&params["turn"]),
            "hook/completed" => self.hook_ran(&params["run"], is_current, out),
            "item/completed" if self.left.remove(&text(&params["item"]["id"])).is_some() => {
                self.ended_beside(&params["item"], out);
            }
            _ if !is_current => {}
            "turn/completed" if is_ours(&params["turn"]["id"], running) => {
                let turn = &params["turn"];
                let outcome = match turn["status"].as_str() {
                    Some("completed") => {
                        let point = running.map(String::from);
                        out.event(Event::Session { id: self.thread.clone().unwrap_or_default(), resume_at: point });
                        Outcome::Done
                    }
                    Some("interrupted") => Outcome::Stopped,
                    _ => self.failed(&turn["error"]),
                };
                let ended = text(&turn["id"]);
                (self.state, self.ended) = (State::Ready, Some(ended.clone()));
                self.predict(&outcome, ended, out);
                self.over(outcome, out);
            }
            "error" if params["willRetry"] == true => {
                let detail = string(&params["error"]["message"]);
                out.event(Event::Progress { phase: Phase::Retrying, detail });
            }
            "model/rerouted" => out.event(Event::Model(text(&params["toModel"]))),
            "turn/plan/updated" => {
                out.event(Event::Tasks(list(&params["plan"]).enumerate().map(|step| task(step, "step")).collect()))
            }
            "serverRequest/resolved" => self.resolved(&params["requestId"], out),
            _ => self.item(method, params, out),
        }
    }

    /// The turn is over, and its commands that still run are not.
    fn over(&mut self, outcome: Outcome, out: &mut Out) {
        let mut turn = take(&mut self.turn);
        if !turn.commands.is_empty() {
            self.left.append(&mut turn.commands);
            self.background(out);
        }
        for command in take(&mut self.waiting) {
            if let Command::Steer(prompt) = command {
                out.untold(&prompt);
            }
        }
        out.event(Event::Done(outcome));
    }
}

impl Codec for Codex {
    fn line(&mut self, line: &str, out: &mut Out) {
        match self.rpc.read(line) {
            Some(Message::Notice { method, params }) => self.notice(&method, &params, out),
            Some(Message::Request { id, method, params }) => self.request(id, &method, &params, out),
            Some(Message::Answer { to, result }) => self.answer(to, result, out),
            None => {}
        }
        self.go_on(out);
    }

    fn command(&mut self, command: Command, out: &mut Out) {
        match command {
            Command::Answer { ask, reply } => self.reply(&ask, reply, out),
            // Codex has not even heard of the turn.
            Command::Interrupt
                if self.waiting.iter().any(|waits| matches!(waits, Command::Prompt(_) | Command::Compact)) =>
            {
                self.over(Outcome::Stopped, out);
            }
            command => self.waiting.push(command),
        }
        self.go_on(out);
    }

    /// Every turn says what it wants, except that Codex keeps what one leaves out.
    fn adapt(&mut self, from: &Session, to: &Session, _: &mut Out) -> bool {
        let Session { model, effort, speed, permission_mode, suggests, .. } = to.clone();
        let mut near = Session { model, effort, speed, permission_mode, suggests, ..from.clone() };
        // One that is too old for it is never told where it starts.
        if let (Some(rules), Some(wanted), ..=162) = (&mut near.compaction, &to.compaction, self.release) {
            rules.starts_at = wanted.starts_at;
        }
        let is_near = near == *to;
        let is_kept =
            from.asked_model().is_some() && to.asked_model().is_none() || from.effort.is_some() && to.effort.is_none();
        self.moved |= from.permission_mode != to.permission_mode;
        self.session = to.clone();
        is_near && !is_kept
    }

    fn retune(&mut self, from: &Session, to: &Session, out: &mut Out) {
        self.change(from, to, out);
        self.go_on(out);
    }

    /// What a turn may touch is settled as it begins.
    fn allow(&mut self, mode: PermissionMode, _: &mut Out) -> bool {
        let is_told = matches!(self.state, State::Starting | State::Running(_));
        if !is_told {
            self.moved = true;
            self.session.permission_mode = mode;
        }
        !is_told
    }

    fn steers(&self) -> bool {
        !self.turn.is_deaf
    }

    fn says_taken(&self) -> bool {
        true
    }

    fn is_heard(&mut self) -> bool {
        take(&mut self.is_heard)
    }

    fn is_spent(&self) -> bool {
        matches!(self.step, Step::Refused(_))
    }

    fn unanswered(&self) -> Option<(String, Duration)> {
        self.awaited()
    }

    fn late(&mut self, out: &mut Out) -> bool {
        self.go_without(out);
        true
    }

    fn lost(&self) -> Vec<String> {
        let agents = self.agents.values().map(|task| format!("subagent: {task}"));
        // In the middle of a turn, its commands run as well.
        self.turn.commands.values().cloned().chain(agents).collect()
    }

    fn save(&self) -> Box<RawValue> {
        written(self)
    }
}
