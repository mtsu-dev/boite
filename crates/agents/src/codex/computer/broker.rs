//! The broker of macOS: the app server of the ChatGPT app, with the client of its Computer Use as its one MCP server.
//!
//! It never runs a model: one word of a turn ends it. A tool that asks to use an app waits for [`Broker::allow`]. What
//! the client did stays on the screen until [`Broker::rest`], which gives it back to the person.

use super::{Answer, answer};
use crate::{
    Out,
    read::{string, words},
    rpc::{self, Fault, Message, Rpc},
    uuid,
};
use serde_json::{Value, json};
use std::time::Duration;

/// How long the app server lets a tool run, with the card that it waits for.
pub const TOOL_SECONDS: u32 = 900;
/// How long it has for anything else, before it is given up.
const START: Duration = Duration::from_secs(15);
const THREAD: Duration = Duration::from_secs(30);
const REST: Duration = Duration::from_secs(3);

const SERVER: &str = "computer-use";
const BUSY: &str = "another Codex Computer Use command of this conversation is still running";
const UNSUPPORTED: i32 = -32601;

/// The signed client, and where it all happens.
#[derive(Clone, Debug)]
pub struct Client {
    pub path: String,
    pub cwd: String,
    /// The `CODEX_HOME` whose `computer-use` folder holds the app: where the client looks for it to end a turn.
    pub home: String,
}

/// What came of a line.
#[derive(Debug, PartialEq)]
pub enum Said {
    /// It takes calls.
    Ready,
    /// It asks to use an app, and waits.
    Asks(Wish),
    /// What the call came to, or why there is nothing.
    Answer(Result<Answer, String>),
    /// The screen is the person's again.
    Rested,
    /// It takes no more calls, and is to be ended.
    Over(String),
}

#[derive(Debug, PartialEq)]
pub struct Wish {
    pub message: String,
    pub title: Option<String>,
    pub params: Value,
}

#[derive(Debug)]
enum Asked {
    Hello,
    Thread,
    Tool,
    Rest,
}

/// A call, from when it is made to its answer.
#[derive(Debug)]
struct Call {
    tool: String,
    given: Value,
    /// It is told, and not only waiting for the end of the turn before.
    is_told: bool,
    /// The question it waits for, with what a yes says.
    asked: Option<(Value, Value)>,
    /// Why somebody said no.
    refusal: Option<String>,
}

#[derive(Debug)]
pub struct Broker {
    rpc: Rpc<Asked>,
    client: Client,
    thread: String,
    turn: String,
    /// The client did something in this turn, which only its end takes off the screen.
    is_used: bool,
    is_resting: bool,
    /// Why the last turn did not end. It is tried once more before anything else is done.
    stuck: Option<String>,
    call: Option<Call>,
    over: Option<String>,
}

impl Broker {
    pub fn open(client: Client, name: &str, version: &str, out: &mut Out) -> Self {
        let mut rpc = Rpc::default();
        let hello = json!({
            "clientInfo": { "name": name, "title": "Boite", "version": version },
            "capabilities": { "mcpServerOpenaiFormElicitation": false },
        });
        rpc.ask(out, "initialize", hello, Asked::Hello);
        let (thread, turn) = (String::new(), uuid('4'));
        Self { rpc, client, thread, turn, is_used: false, is_resting: false, stuck: None, call: None, over: None }
    }

    /// How long it has for what it does now, when that is not a call: whoever keeps the time says it is [late](Self::late).
    pub fn patience(&self) -> Option<Duration> {
        match () {
            () if self.over.is_some() => None,
            () if self.thread.is_empty() => Some(START + THREAD),
            () => self.is_resting.then_some(REST),
        }
    }

    /// It did not answer in time. One that would still act on the screen later is given up.
    pub fn late(&mut self, waited: Duration, out: &mut Out) -> Vec<Said> {
        let what = match () {
            () if self.is_resting => {
                return self.rested(Err("it did not answer in time".into()), out);
            }
            () if self.thread.is_empty() => "initialize",
            () => "mcpServer/tool/call",
        };
        self.end(format!("the app-server did not answer {what} within {} s", waited.as_secs()))
    }

    /// Calls a tool, whose answer comes as a [`Said::Answer`].
    pub fn call(&mut self, tool: &str, given: Value, out: &mut Out) -> Result<(), String> {
        if let Some(over) = &self.over {
            return Err(over.clone());
        }
        if self.call.is_some() {
            return Err(BUSY.into());
        }
        self.call = Some(Call { tool: tool.into(), given, is_told: false, asked: None, refusal: None });
        if self.stuck.is_some() && !self.is_resting {
            self.ask_to_rest(out);
        }
        self.go_on(out);
        Ok(())
    }

    /// Tells the call that waits, unless the turn before is not over.
    fn go_on(&mut self, out: &mut Out) {
        let Some(call) = self.call.as_mut().filter(|call| !call.is_told && !self.is_resting) else { return };
        (call.is_told, self.is_used) = (true, true);
        let turn = json!({ "thread_id": self.thread, "session_id": self.thread, "turn_id": self.turn });
        let params = json!({
            "threadId": self.thread, "server": SERVER, "tool": call.tool, "arguments": call.given,
            "_meta": { "x-codex-turn-metadata": turn },
        });
        self.rpc.ask(out, "mcpServer/tool/call", params, Asked::Tool);
    }

    /// Somebody answered what it asked last, or says why nobody did.
    pub fn allow(&mut self, decision: Result<(), String>, out: &mut Out) {
        let Some(call) = &mut self.call else { return };
        let Some((id, yes)) = call.asked.take() else { return };
        match decision {
            Ok(()) => rpc::answer(out, &id, json!({ "action": "accept", "content": yes })),
            Err(why) => {
                call.refusal.get_or_insert(why);
                rpc::answer(out, &id, json!({ "action": "decline" }));
            }
        }
    }

    /// Takes off the screen what it put there, unless a call runs or nothing is there. Says whether it is asked to.
    pub fn rest(&mut self, out: &mut Out) -> bool {
        let is_due = self.is_used && self.over.is_none() && self.call.is_none() && !self.is_resting;
        if is_due {
            self.ask_to_rest(out);
        }
        is_due
    }

    /// The command of the client itself, which Codex runs: the client trusts nobody else.
    fn ask_to_rest(&mut self, out: &mut Out) {
        (self.is_used, self.is_resting) = (false, true);
        let over = json!({ "type": "agent-turn-complete", "thread-id": self.thread, "turn-id": self.turn });
        let params = json!({
            "command": [self.client.path, "turn-ended", over.to_string()],
            "cwd": self.client.cwd,
            "env": { "CODEX_HOME": self.client.home },
            "sandboxPolicy": { "type": "dangerFullAccess" },
            "timeoutMs": (REST - Duration::from_secs(1)).as_millis() as u64,
        });
        self.rpc.ask(out, "command/exec", params, Asked::Rest);
    }

    fn rested(&mut self, result: Result<Value, String>, out: &mut Out) -> Vec<Said> {
        self.is_resting = false;
        let failure = match result {
            Ok(told) if told["exitCode"] == 0 => None,
            Ok(_) => Some("turn-ended did not exit successfully".into()),
            Err(why) => Some(why),
        };
        let Some(why) = failure else {
            (self.turn, self.stuck) = (uuid('4'), None);
            self.go_on(out);
            return vec![Said::Rested];
        };
        let why = format!("command/exec failed to end the previous turn: {why}");
        if self.stuck.is_some() {
            return self.end(why);
        }
        self.stuck = Some(why);
        if self.call.is_some() {
            self.ask_to_rest(out);
        }
        vec![]
    }

    /// It takes nothing more. The call that waits has its answer first.
    fn end(&mut self, why: String) -> Vec<Said> {
        if self.over.is_some() {
            return vec![];
        }
        let is_new = self.thread.is_empty();
        let why = if is_new { format!("the Codex Computer Use broker did not start: {why}") } else { why };
        self.over = Some(why.clone());
        let answer = self.call.take().map(|_| Said::Answer(Err(why.clone())));
        answer.into_iter().chain([Said::Over(why)]).collect()
    }

    /// Its process ended, after it complained of `complaint`.
    pub fn gone(&mut self, code: Option<i32>, complaint: &str) -> Vec<Said> {
        let code = code.map_or("none".into(), |code| code.to_string());
        let complaint = complaint.to_lowercase();
        let is_login = ["authentication", "bearer", "token"].iter().any(|word| complaint.contains(word));
        let login = if is_login { ": it reported an authentication failure" } else { "" };
        self.end(format!("the app-server exited (code {code}){login}"))
    }

    pub fn hear(&mut self, line: &str, out: &mut Out) -> Vec<Said> {
        if self.over.is_some() || line.trim().is_empty() {
            return vec![];
        }
        if !serde_json::from_str::<Value>(line).is_ok_and(|line| line.is_object()) {
            return self.end("the app-server wrote a line that is not a JSON object".into());
        }
        let refused = |fault: Fault| format!("the app-server refused: {}", fault.message);
        match self.rpc.read(line) {
            Some(Message::Notice { method, .. } | Message::Request { method, .. }) if is_of_a_model(&method) => {
                self.end(format!("the app-server started model-turn activity ({method}), which Boite never asks for"))
            }
            Some(Message::Request { id, method, params }) if method == "mcpServer/elicitation/request" => {
                self.asks(id, &params, out)
            }
            Some(Message::Request { id, .. }) => {
                rpc::refuse(out, &id, UNSUPPORTED, "Unsupported server request");
                vec![]
            }
            Some(Message::Answer { to, result }) => match (to, result.map_err(refused)) {
                (Asked::Hello, Ok(_)) => {
                    rpc::notify(out, "initialized", json!({}));
                    let thread = json!({
                        "cwd": self.client.cwd, "approvalPolicy": "never", "sandbox": "danger-full-access",
                        "ephemeral": true, "serviceName": "boite_desktop",
                    });
                    self.rpc.ask(out, "thread/start", thread, Asked::Thread);
                    vec![]
                }
                (Asked::Thread, Ok(told)) => match string(&told["thread"]["id"]).filter(|id| !id.is_empty()) {
                    Some(id) => {
                        self.thread = id;
                        vec![Said::Ready]
                    }
                    None => self.end("the app-server started no thread".into()),
                },
                (Asked::Hello | Asked::Thread, Err(why)) => self.end(why),
                (Asked::Rest, result) => self.rested(result, out),
                (Asked::Tool, result) => self.answered(result),
            },
            // How it starts, and how its server does.
            Some(Message::Notice { .. }) | None => vec![],
        }
    }

    fn asks(&mut self, id: Value, params: &Value, out: &mut Out) -> Vec<Said> {
        let Some(call) = self.call.as_mut().filter(|call| call.is_told) else {
            rpc::answer(out, &id, json!({ "action": "decline" }));
            return vec![];
        };
        call.asked = Some((id, shortest(&params["requestedSchema"])));
        let message = string(&params["message"]).filter(|message| !message.is_empty());
        let about = &params["_meta"];
        vec![Said::Asks(Wish {
            message: message.unwrap_or_else(|| "Allow Codex Computer Use to use this app?".into()),
            title: string(&about["tool_title"]),
            params: about["tool_params"].clone(),
        })]
    }

    fn answered(&mut self, result: Result<Value, String>) -> Vec<Said> {
        let refusal = self.call.take().and_then(|call| call.refusal);
        let told = refusal.map_or(result, Err);
        vec![Said::Answer(
            told.and_then(|told| answer::of_mcp(&told).ok_or_else(|| "the broker answered without content".into())),
        )]
    }
}

fn is_of_a_model(method: &str) -> bool {
    method.starts_with("turn/") || method.starts_with("item/")
}

/// What a yes says: the shortest one that is offered, never one that outlives the broker.
fn shortest(form: &Value) -> Value {
    let offered = form["properties"]["persist"]["enum"].as_array().into_iter().flatten().map(words);
    let offered: Vec<&str> = offered.collect();
    let found = ["session", "once"].into_iter().find(|name| offered.contains(name)).or(offered.first().copied());
    found.map_or(json!({}), |persist| json!({ "persist": persist }))
}

/// The settings of the app server, in a folder of its own: no model, no shell, no network, and one MCP server.
///
/// Even a turn that somebody started by mistake would reach nothing, for its provider is a port that is closed.
pub fn config(client: &Client, codex: &str) -> String {
    let [path, cwd, codex] = [&*client.path, &client.cwd, codex].map(|text| Value::from(text).to_string());
    let off = [
        "features.shell_tool",
        "features.unified_exec",
        "features.multi_agent",
        "features.memories",
        "memories.use_memories",
        "memories.generate_memories",
        "features.remote_plugin",
        "features.plugins",
        "features.remote_control",
        "features.hooks",
        "analytics.enabled",
    ];
    let off: String = off.map(|key| format!("{key}=false\n")).concat();
    format!(
        "model_provider=\"direct_disabled\"\nmodel=\"direct-disabled\"\nmodel_providers.direct_disabled={{ name = \
         \"Direct dispatch disabled provider\", base_url = \"http://127.0.0.1:9/v1\", wire_api = \"responses\", \
         request_max_retries = 0, stream_max_retries = 0, supports_websockets = false, requires_openai_auth = false \
         }}\n{off}otel.exporter=\"none\"\nweb_search=\"disabled\"\nhistory.persistence=\"none\"\nmcp_servers={{\
         \"{SERVER}\" = {{ command = {path}, args = [\"mcp\"], cwd = {cwd}, enabled = true, startup_timeout_sec = 30, \
         tool_timeout_sec = {TOOL_SECONDS}, env = {{ CODEX_CLI_PATH = {codex} }} }}}}\nplugins={{}}\n"
    )
}

/// All that the app server finds in its environment: folders of its own, the programs of the system, and the language.
pub fn environment(home: &str, temp: &str, of: impl Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    let own = [
        ("HOME", temp),
        ("CODEX_HOME", home),
        ("PATH", "/usr/bin:/bin:/usr/sbin:/sbin"),
        ("TMPDIR", temp),
        ("NO_COLOR", "1"),
        ("CLICOLOR", "0"),
    ];
    let own = own.map(|(name, value)| (name.to_string(), value.to_string()));
    let kept = ["USER", "LOGNAME", "LANG", "LC_ALL", "LC_CTYPE", "SHELL", "TERM"].into_iter();
    own.into_iter()
        .chain(kept.filter_map(|name| Some((name.into(), of(name).filter(|value| !value.is_empty())?))))
        .collect()
}

#[cfg(test)]
mod tests;
