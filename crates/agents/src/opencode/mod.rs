//! OpenCode 2 as an agent of the protocol, led through its own server.
//!
//! What it offers for the protocol itself does not say what it leaves running, which quota it waits for, nor what its
//! subagents ask. [`Bridge`] stands in its place: it hears what Boite asks, has the server of OpenCode called, and tells
//! what that one says in the words of the protocol, with a few of its own. It opens no file, starts nothing and reads no
//! clock. [`Do`] is what it wants done, and whoever does it says what came of it.

mod asks;
pub mod config;
mod content;
mod controls;
mod events;
mod limit;
mod opening;
mod run;
#[cfg(test)]
mod tests;
mod work;

use crate::{
    Out,
    read::words,
    rpc::{Fault, Message, Rpc, answer, notify, refuse},
};
use asks::{Asked, Form};
pub use content::Read;
use controls::{Change, Controls};
use opening::Opening;
use run::{Ending, Run};
use serde_json::{Map, Value, json};
use std::{collections::BTreeMap, time::Duration};
use work::Work;

/// How long the server may take to answer.
const PATIENCE: Duration = Duration::from_secs(30);

/// What the bridge says, and what it wants done.
#[derive(Debug, Default)]
pub struct Steps {
    /// Lines for Boite.
    pub out: Out,
    pub todo: Vec<Do>,
}

#[derive(Debug, PartialEq)]
pub enum Do {
    /// To start the server, in the place of the one that runs.
    Start(Start),
    Call(Call),
    /// To keep how many tokens fit in the window here, for the next process.
    Remember(String, u64),
}

/// What the server is started with, beside what the person configured.
#[derive(Debug, Default, PartialEq)]
pub struct Start {
    servers: Map<String, Value>,
    buffer: Option<u64>,
}

impl Start {
    /// The inline configuration, from the one that is there.
    pub fn config(&self, own: Option<&str>) -> Option<String> {
        let mut config = config::read(own)?;
        config::lead(&mut config, &self.servers, self.buffer);
        Some(Value::Object(config).to_string())
    }
}

/// A request to the server. An answer without a body is `null`.
#[derive(Debug, PartialEq)]
pub struct Call {
    pub method: &'static str,
    pub path: String,
    pub body: Option<Value>,
    pub to: To,
    /// To wait so long before.
    pub after: Duration,
    pub patience: Duration,
}

/// What an answer of the server is for. A number is that of a prompt.
#[derive(Clone, Debug, PartialEq)]
pub enum To {
    Session,
    /// What the conversation offers, by its place in [`Opening::parts`], and which [reading](Bridge::reading) of the
    /// server it is of.
    Part(usize, u64),
    Control(Value, Change),
    Removal(Value),
    /// What the conversation cost before the prompt.
    Before(u64),
    /// The words of a prompt, or some added to it.
    Admission(u64),
    /// What the person answered.
    Reply(u64),
    /// What the conversation cost after the prompt.
    Cost(u64),
    /// The prompt was interrupted, and ends with that.
    Interrupted(u64),
    Nothing,
}

#[derive(Debug, Default, PartialEq)]
enum Server {
    #[default]
    Off,
    Starting,
    On,
}

#[derive(Debug)]
pub struct Bridge {
    /// What it asks Boite.
    rpc: Rpc<Asked>,
    cwd: String,
    read: Read,
    /// How many tokens a conversation may reach before OpenCode sums it up.
    limit: Option<u64>,
    /// How many fit in the window, by conversation and by folder, as far as an earlier process saw.
    windows: BTreeMap<String, u64>,
    server: Server,
    /// Whether the server read what the person configured, and how often one said so.
    is_read: bool,
    reading: u64,
    buffer: Option<u64>,
    servers: Map<String, Value>,
    conversation: String,
    controls: Controls,
    opening: Option<Opening>,
    prompts: u64,
    run: Option<Run>,
    ending: Option<Ending>,
    /// What the conversation cost so far, when the server said it.
    cost: Option<f64>,
    /// The name of each call of a prompt, and what it was given.
    calls: BTreeMap<String, (String, Value)>,
    /// What waits for the person, by the server's name for it: the number of the request, and where its answer goes.
    asks: BTreeMap<String, (u64, String)>,
    forms: BTreeMap<String, Form>,
    work: Work,
    compactions: u64,
    /// The one that goes on.
    compacting: Option<String>,
}

impl Bridge {
    pub fn new(cwd: String, limit: Option<u64>, windows: BTreeMap<String, u64>, read: Read) -> Self {
        Self {
            cwd,
            limit,
            windows,
            read,
            rpc: Rpc::default(),
            server: Server::Off,
            is_read: false,
            reading: 0,
            buffer: None,
            servers: Map::new(),
            conversation: String::new(),
            controls: Controls::default(),
            opening: None,
            prompts: 0,
            run: None,
            ending: None,
            cost: None,
            calls: BTreeMap::new(),
            asks: BTreeMap::new(),
            forms: BTreeMap::new(),
            work: Work::default(),
            compactions: 0,
            compacting: None,
        }
    }

    /// A line of Boite.
    pub fn line(&mut self, line: &str, steps: &mut Steps) {
        match self.rpc.read(line) {
            Some(Message::Request { id, method, params }) => self.asked(id, &method, &params, steps),
            Some(Message::Notice { method, .. }) if method == "session/cancel" => self.stop(steps),
            Some(Message::Notice { .. }) | None => {}
            Some(Message::Answer { to, result }) => self.decided(to, &result.unwrap_or_default(), steps),
        }
    }

    fn asked(&mut self, id: Value, method: &str, params: &Value, steps: &mut Steps) {
        match method {
            "initialize" => {
                let can = json!({ "loadSession": true, "promptCapabilities": { "image": true },
                    "mcpCapabilities": { "http": true }, "sessionCapabilities": { "delete": {} } });
                let own = json!({ "name": "OpenCode", "version": "2.0.0" });
                let about = json!({ "protocolVersion": 1, "agentInfo": own, "agentCapabilities": can });
                answer(&mut steps.out, &id, about);
            }
            "session/new" | "session/load" => self.open(id, params, steps),
            "session/set_config_option" => {
                self.set(id, words(&params["configId"]), words(&params["value"]), steps);
            }
            "session/set_mode" => self.set(id, "mode", words(&params["modeId"]), steps),
            "session/delete" => {
                let path = format!("/api/session/{}", encode(words(&params["sessionId"])));
                steps.call("DELETE", path, None, To::Removal(id));
            }
            "session/prompt" => self.prompt(id, &params["prompt"], steps),
            "_session/steering" => self.steer(id, &params["prompt"], steps),
            _ => refuse(&mut steps.out, &id, -32601, &format!("OpenCode bridge does not implement {method}")),
        }
    }

    /// An answer of the server.
    pub fn told(&mut self, to: To, result: Result<Value, Fault>, steps: &mut Steps) {
        match to {
            To::Session => self.opens(None, result, steps),
            To::Part(part, reading) => self.opens(Some((part, reading)), result, steps),
            To::Control(request, change) => match result {
                Ok(_) => {
                    self.controls.changed(change);
                    self.remember(steps);
                    answer(&mut steps.out, &request, json!({ "configOptions": self.controls.options() }));
                }
                Err(fault) => steps.fail(&request, &fault),
            },
            To::Removal(request) => match result {
                Ok(_) => answer(&mut steps.out, &request, json!({})),
                Err(fault) => steps.fail(&request, &fault),
            },
            To::Before(prompt) => {
                self.cost = result.ok().and_then(|told| cost(&told["data"]));
                if self.is_at(prompt) {
                    self.go(steps);
                }
            }
            To::Admission(prompt) => self.admitted(prompt, result, steps),
            To::Reply(prompt) => {
                if let Err(fault) = result
                    && let Some(run) = self.run.as_mut().filter(|run| run.number == prompt)
                {
                    run.failure.get_or_insert(fault.message);
                }
            }
            To::Cost(prompt) => self.costs(prompt, result, steps),
            To::Interrupted(prompt) => self.closes(prompt, steps),
            To::Nothing => {}
        }
    }

    fn set(&mut self, request: Value, option: &str, value: &str, steps: &mut Steps) {
        match self.controls.change(option, value) {
            Ok(change) => {
                let (part, body) = change.request();
                steps.call("POST", self.path(part), Some(body), To::Control(request, change));
            }
            Err(message) => steps.fail(&request, &Fault { code: -32602, message, data: Value::Null }),
        }
    }

    /// Something of the conversation, for Boite.
    fn tell(&self, update: Value, steps: &mut Steps) {
        notify(&mut steps.out, "session/update", json!({ "sessionId": self.conversation, "update": update }));
    }

    fn path(&self, part: &str) -> String {
        format!("/api/session/{}/{part}", encode(&self.conversation))
    }
}

impl Steps {
    fn call(&mut self, method: &'static str, path: String, body: Option<Value>, to: To) {
        self.todo.push(Do::Call(Call { method, path, body, to, after: Duration::ZERO, patience: PATIENCE }));
    }

    fn fail(&mut self, request: &Value, Fault { code, message, data }: &Fault) {
        let error = json!({ "code": code, "message": message, "data": data });
        self.out.send(&json!({ "jsonrpc": "2.0", "id": request, "error": error }));
    }
}

fn cost(session: &Value) -> Option<f64> {
    session["cost"].as_f64().filter(|cost| cost.is_finite() && *cost >= 0.0)
}

/// A text as a part of an address.
fn encode(text: &str) -> String {
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte);
    text.bytes().map(|byte| if is_plain(byte) { char::from(byte).into() } else { format!("%{byte:02X}") }).collect()
}
