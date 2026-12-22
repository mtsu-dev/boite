//! Codex, as `codex app-server` speaks: JSON-RPC, one conversation a process.
//!
//! What Codex cannot take yet waits here: a prompt until the conversation is open, a stop or an addition until the
//! turn has its name.

mod account;
mod asks;
mod items;
mod past;
#[cfg(test)]
mod tests;

use crate::{
    Codec, Command, Event, Launch, Out, Outcome, Prompt, Session,
    rpc::{self, Fault, Message, Rpc},
};
use account::Counts;
pub use account::{limits, next_reset};
use api::{
    accounts::Window,
    threads::{PermissionMode, Phase},
};
use asks::Wait;
pub use past::File;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// Subagents are conversations of Boite, so Codex's own stay off.
const ALONE: [&str; 4] = ["--config", "features.multi_agent=false", "--config", "features.multi_agent_v2=false"];
/// What an answer apart does without: the tools of its own that it lets one turn off, and what brings those of others.
const TOOLS: [&str; 6] = ["shell_tool", "view_image", "goals", "plugins", "apps", "hooks"];

pub fn launch(session: &Session) -> Launch {
    let mut args = [session.args.clone(), ALONE.map(String::from).to_vec()].concat();
    if session.bare {
        args.extend(TOOLS.iter().flat_map(|tool| ["--config".into(), format!("features.{tool}=false")]));
    }
    Launch { program: session.program.clone(), args, env: vec![] }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Codex {
    rpc: Rpc<Asked>,
    session: Session,
    /// Codex's own name for the conversation.
    thread: Option<String>,
    state: State,
    /// What Codex has not been told yet, in order.
    waiting: Vec<Command>,
    turn: Turn,
    /// The commands that outlived their turn, by the id of their call.
    left: BTreeMap<String, String>,
    /// Its skills, once it listed them.
    skills: Option<BTreeSet<String>>,
    /// Where a command may write, as the person's own configuration has it.
    workspace: Value,
    /// The person's MCP servers, each turned off, for a bare session.
    servers_off: Value,
    /// The person chose how long Codex waits for the MCP servers.
    has_grace: bool,
    /// The permission mode is no longer the one the conversation was opened with.
    moved: bool,
    /// What the conversation has used, and what of it is in the window.
    total: Option<Counts>,
    context: u64,
    limits: Vec<Window>,
}

/// What an answer of Codex is for.
#[derive(Debug, Serialize, Deserialize)]
enum Asked {
    Hello,
    Config,
    Skills,
    Models,
    Open,
    Unarchive,
    Turn,
    /// Whether the turn takes what is added to it.
    Steer(Prompt),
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
    /// The text being written: whether it is reasoning, and which piece of it.
    writing: Option<(bool, String)>,
    /// The last message that came word by word.
    spoken: String,
    /// The commands that run, by the id of their call.
    commands: BTreeMap<String, String>,
    /// The person asked for this turn to summarise the conversation.
    is_compaction: bool,
    /// It takes nothing more.
    is_deaf: bool,
    /// What the window held before the summary that is being made.
    compacting: Option<u64>,
    /// What Codex waits for, by the id of its card, with the id of its request.
    asks: BTreeMap<String, (Value, Wait)>,
    /// The answers to a request that asked several questions, until it has them all.
    answers: BTreeMap<String, Value>,
}

impl Codex {
    pub fn open(session: &Session, out: &mut Out) -> Self {
        let mut codex = Self { session: session.clone(), thread: session.resume.clone(), ..Self::default() };
        let hello = json!({
            "clientInfo": { "name": "boite", "title": null, "version": env!("CARGO_PKG_VERSION") },
            "capabilities": { "experimentalApi": true },
        });
        codex.rpc.ask(out, "initialize", hello, Asked::Hello);
        codex
    }

    fn answer(&mut self, to: Asked, result: Result<Value, Fault>, out: &mut Out) {
        match (to, result) {
            (Asked::Hello, Ok(_)) => {
                rpc::notify(out, "initialized", json!({}));
                self.rpc.ask(out, "config/read", json!({ "cwd": self.session.cwd }), Asked::Config);
                self.rpc.ask(out, "model/list", json!({}), Asked::Models);
                self.list_skills(false, out);
            }
            (Asked::Config, result) => {
                let config = &result.unwrap_or_default()["config"];
                self.workspace = config["sandbox_workspace_write"].clone();
                self.has_grace = !config["mcp_optional_startup_grace_ms"].is_null();
                let servers = config["mcp_servers"].as_object().into_iter().flat_map(|servers| servers.keys());
                self.servers_off = servers.map(|name| (name.clone(), json!({ "enabled": false }))).collect();
                self.open_thread(out);
            }
            (Asked::Skills, listed) => self.skills_listed(&listed.unwrap_or_default(), out),
            (Asked::Models, Ok(listed)) => out.event(Event::Models(account::models(&listed))),
            (Asked::Open, Ok(opened)) => {
                let id = text(&opened["thread"]["id"]);
                (self.state, self.thread, self.session.resume_at) = (State::Ready, Some(id.clone()), None);
                out.event(Event::Session { id, resume_at: None });
            }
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
            (to @ (Asked::Hello | Asked::Open | Asked::Unarchive | Asked::Turn), Err(fault)) => {
                self.over(account::failed(&json!({ "message": fault.message }), &self.limits), out);
                self.state = if matches!(to, Asked::Turn) { State::Ready } else { State::Shut };
            }
            (Asked::Models, Err(_)) | (Asked::Steer(_), Ok(_)) | (Asked::Nothing, _) => {}
        }
    }

    fn open_thread(&mut self, out: &mut Out) {
        let Session { cwd, permission_mode, instructions, .. } = &self.session;
        let (approval, sandbox) = policy(*permission_mode);
        let mut config = json!({ "tools.update_plan.enabled": true });
        if !self.has_grace {
            // Codex leaves out the servers that are not up by then, and a cold `npx` takes a while.
            config["mcp_optional_startup_grace_ms"] = json!(10_000);
        }
        for server in &self.session.servers {
            config[format!("mcp_servers.{}", server.name)] =
                json!({ "url": server.url, "bearer_token_env_var": api::agent::env::TOKEN });
        }
        let instructions = Some(instructions).filter(|text| !text.is_empty());
        let mut thread = json!({ "cwd": cwd, "model": model(&self.session), "approvalPolicy": approval,
            "sandbox": sandbox, "config": config, "developerInstructions": instructions });
        if self.session.bare || self.session.private {
            thread["ephemeral"] = json!(true);
        }
        if self.session.bare {
            (thread["approvalPolicy"], thread["sandbox"]) = (json!("never"), json!("read-only"));
            thread["config"] =
                json!({ "mcp_servers": self.servers_off, "project_doc_max_bytes": 0, "web_search": "disabled" });
        }
        let method = match &self.thread {
            Some(id) => {
                thread["threadId"] = json!(id);
                thread["excludeTurns"] = json!(true);
                match &self.session.resume_at {
                    Some(turn) => {
                        thread["lastTurnId"] = json!(turn);
                        "thread/fork"
                    }
                    None => "thread/resume",
                }
            }
            None => "thread/start",
        };
        (self.state, self.moved) = (State::Opening, false);
        self.rpc.ask(out, method, thread, Asked::Open);
    }

    /// Tells Codex whatever it can take now.
    fn go_on(&mut self, out: &mut Out) {
        while !self.waiting.is_empty() {
            match (&self.state, &self.waiting[0]) {
                (State::Shut, Command::Prompt(_) | Command::Compact) => return self.open_thread(out),
                // It may name a skill.
                (State::Ready, Command::Prompt(prompt)) if prompt.text.starts_with('/') && self.skills.is_none() => {
                    return;
                }
                (State::Opening | State::Starting, _) | (State::Running(_), Command::Prompt(_) | Command::Compact) => {
                    return;
                }
                _ => {}
            }
            let command = self.waiting.remove(0);
            let thread = &self.thread;
            match (command, &self.state) {
                (Command::Prompt(prompt), _) => self.start(prompt, out),
                (Command::Compact, _) => {
                    self.rpc.ask(out, "thread/compact/start", json!({ "threadId": thread }), Asked::Turn);
                    self.state = State::Starting;
                    self.turn.is_compaction = true;
                }
                (Command::Steer(prompt), State::Running(turn)) => {
                    let input = self.input(prompt.clone());
                    let more = json!({ "threadId": thread, "expectedTurnId": turn, "input": input });
                    self.rpc.ask(out, "turn/steer", more, Asked::Steer(prompt));
                }
                (Command::Interrupt, State::Running(turn)) => {
                    let turn = json!({ "threadId": thread, "turnId": turn });
                    self.rpc.ask(out, "turn/interrupt", turn, Asked::Nothing);
                }
                // The turn they were for is over.
                (Command::Steer(prompt), _) => out.untold(&prompt),
                (Command::Interrupt | Command::Answer { .. }, _) => {}
            }
        }
    }

    fn start(&mut self, prompt: Prompt, out: &mut Out) {
        let Session { effort, speed, permission_mode, .. } = &self.session;
        let mut turn = json!({ "threadId": self.thread, "input": self.input(prompt), "model": model(&self.session),
            "effort": effort, "serviceTier": speed.as_deref().unwrap_or("default") });
        if self.moved {
            let (approval, sandbox) = policy(*permission_mode);
            turn["approvalPolicy"] = json!(approval);
            turn["sandboxPolicy"] = self.sandbox(sandbox);
        }
        self.rpc.ask(out, "turn/start", turn, Asked::Turn);
        self.state = State::Starting;
    }

    /// The same sandbox in the words of `turn/start`, which forgets the person's configuration unless it is repeated.
    fn sandbox(&self, name: &str) -> Value {
        let own = &self.workspace;
        match name {
            "workspace-write" => json!({
                "type": "workspaceWrite",
                "writableRoots": own["writable_roots"].as_array().cloned().unwrap_or_default(),
                "networkAccess": own["network_access"] == true,
                "excludeTmpdirEnvVar": own["exclude_tmpdir_env_var"] == true,
                "excludeSlashTmp": own["exclude_slash_tmp"] == true,
            }),
            "read-only" => json!({ "type": "readOnly", "networkAccess": false }),
            _ => json!({ "type": "dangerFullAccess" }),
        }
    }

    fn input(&self, prompt: Prompt) -> Vec<Value> {
        let (text, images) = prompt.split();
        let say = |text: String| json!({ "type": "text", "text": text, "text_elements": [] });
        // The menu writes `/name`, and Codex reads `$name`.
        let skill = text.strip_prefix('/').filter(|rest| {
            let name = rest.split(char::is_whitespace).next().unwrap_or_default();
            self.skills.as_ref().is_some_and(|skills| skills.contains(name))
        });
        let mut input = vec![say(skill.map_or_else(|| text.clone(), |rest| format!("${rest}")))];
        input.extend(
            images
                .into_iter()
                .map(|(mime_type, data)| json!({ "type": "image", "url": format!("data:{mime_type};base64,{data}") })),
        );
        input
    }

    fn started(&mut self, turn: &Value) {
        if let (State::Starting, Some(id)) = (&self.state, turn["id"].as_str()) {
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
        match method {
            "account/rateLimits/updated" => self.limits(&params["rateLimits"], out),
            "skills/changed" => self.list_skills(true, out),
            "thread/tokenUsage/updated" => self.usage(&params["tokenUsage"], is_current, out),
            "turn/started" => self.started(&params["turn"]),
            "item/completed" if self.left.remove(&text(&params["item"]["id"])).is_some() => self.background(out),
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
                    _ => account::failed(&turn["error"], &self.limits),
                };
                self.state = State::Ready;
                self.over(outcome, out);
            }
            "error" if params["willRetry"] == true => {
                let detail = params["error"]["message"].as_str().map(String::from);
                out.event(Event::Progress { phase: Phase::Retrying, detail });
            }
            "model/rerouted" => out.event(Event::Model(text(&params["toModel"]))),
            "turn/plan/updated" => out.event(Event::Tasks(items::tasks(&params["plan"]))),
            "serverRequest/resolved" => self.resolved(&params["requestId"], out),
            _ => self.item(method, params, out),
        }
    }

    /// The turn is over, and its commands that still run are not.
    fn over(&mut self, outcome: Outcome, out: &mut Out) {
        let mut turn = std::mem::take(&mut self.turn);
        if !turn.commands.is_empty() {
            self.left.append(&mut turn.commands);
            self.background(out);
        }
        for command in std::mem::take(&mut self.waiting) {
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
        let Session { effort, speed, permission_mode, .. } = to.clone();
        let is_near = Session { model: to.model.clone(), effort, speed, permission_mode, ..from.clone() } == *to;
        let is_kept = model(from).is_some() && model(to).is_none() || from.effort.is_some() && to.effort.is_none();
        self.moved |= from.permission_mode != to.permission_mode;
        self.session = to.clone();
        is_near && !is_kept
    }

    fn steers(&self) -> bool {
        !self.turn.is_deaf
    }

    fn save(&self) -> Value {
        json!(self)
    }
}

/// The model to ask for. `default` is Boite's word for the one of the person's own configuration.
fn model(session: &Session) -> Option<&str> {
    session.model.as_deref().filter(|model| *model != "default")
}

/// When Codex asks, and what it can touch without asking.
fn policy(mode: PermissionMode) -> (&'static str, &'static str) {
    match mode {
        PermissionMode::Default | PermissionMode::AcceptEdits => ("on-request", "workspace-write"),
        PermissionMode::Plan => ("never", "read-only"),
        PermissionMode::BypassPermissions | PermissionMode::Yolo | PermissionMode::DontAsk => {
            ("never", "danger-full-access")
        }
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().into()
}
