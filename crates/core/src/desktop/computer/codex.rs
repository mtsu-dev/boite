//! The broker of macOS. The `codex` in the ChatGPT app starts the signed client of Codex Computer Use as an MCP server,
//! and hands on what each of its tools is told.
//!
//! How it is asked, and what keeps it from more, come from codex-computer-use-mcp, MIT, Copyright (c) 2026 Thomas
//! Mustier: `THIRD_PARTY_NOTICES.md`.

use super::{
    answers::Answer,
    broker::{Asks, Heard, Speaks},
};
use crate::{update::VERSION, words};
use agents::{
    Out,
    rpc::{self, Message, Rpc},
};
use api::MessageId;
use host::Spec;
use serde::{Deserialize, de::IgnoredAny};
use serde_json::{Map, Value, json};
use std::{env, fs, mem::take, path::Path};

/// What it finds of the variables of the core.
const VARIABLES: [&str; 7] = ["USER", "LOGNAME", "LANG", "LC_ALL", "LC_CTYPE", "SHELL", "TERM"];

/// What an answer is for.
enum To {
    Begin,
    Thread,
    Call,
    Rest,
}

pub struct Codex {
    rpc: Rpc<To>,
    work: String,
    client: String,
    /// Where the client looks for its app.
    home: String,
    thread: String,
    turn: String,
}

impl Codex {
    /// Gives how it starts, in a folder where nothing of the person is found: not their settings, not their account.
    pub fn new(
        folder: &Path,
        codex: &Path,
        app: &Path,
        client: &Path,
        home: Option<&Path>,
    ) -> anyhow::Result<(Spec, Self)> {
        let (work, own) = (folder.join("work"), folder.join("codex-home"));
        host::private_folder(&work)?;
        host::private_folder(&own)?;
        let [folder_text, work_text, own_text, codex, client] =
            [folder, &work, &own, codex, client].map(|path| path.to_string_lossy().into_owned());
        fs::write(own.join("config.toml"), settings(&work_text, &client, &codex))?;
        let home = match home {
            Some(home) => home.to_path_buf(),
            None => beside(folder, app)?,
        };
        let others = env::vars_os().filter_map(|(name, _)| name.into_string().ok());
        let others = others.filter(|name| !VARIABLES.contains(&&**name)).map(|name| (name, None));
        let given = [
            ("HOME", folder_text.clone()),
            ("TMPDIR", folder_text),
            ("CODEX_HOME", own_text),
            ("PATH", "/usr/bin:/bin:/usr/sbin:/sbin".into()),
            ("NO_COLOR", "1".into()),
            ("CLICOLOR", "0".into()),
        ];
        let spec = Spec {
            program: codex,
            args: vec!["app-server".into(), "--stdio".into()],
            env: others.chain(given.map(|(name, value)| (name.into(), Some(value)))).collect(),
            cwd: work_text.clone(),
            ..Spec::default()
        };
        let home = home.to_string_lossy().into();
        Ok((spec, Self { rpc: Rpc::default(), work: work_text, client, home, thread: String::new(), turn: new_turn() }))
    }

    fn ask(&mut self, out: &mut String, method: &str, params: &Value, to: To) {
        said(out, |out| {
            let _ = self.rpc.ask(out, method, params, to);
        });
    }

    /// What was asked is answered.
    fn answered(&mut self, out: &mut String, to: To, result: Result<Value, String>) -> Result<Option<Heard>, String> {
        match to {
            To::Begin => {
                result?;
                said(out, |out| rpc::notify(out, "initialized", json!({})));
                let params = json!({
                    "cwd": self.work, "approvalPolicy": "never", "sandbox": "danger-full-access", "ephemeral": true,
                    "serviceName": "boite_desktop",
                });
                self.ask(out, "thread/start", &params, To::Thread);
                Ok(None)
            }
            To::Thread => {
                let started = result?;
                let id = started["thread"]["id"].as_str().ok_or("the app-server started no thread")?;
                self.thread = id.into();
                Ok(Some(Heard::Ready))
            }
            To::Call => Ok(Some(Heard::Done(result.and_then(answer)))),
            To::Rest => {
                let done = match result {
                    Ok(done) if done["exitCode"] == 0 => Ok(()),
                    Ok(_) => Err("turn-ended did not exit successfully".into()),
                    Err(why) => Err(why),
                };
                if done.is_ok() {
                    self.turn = new_turn();
                }
                Ok(Some(Heard::Rested(done.map_err(|why| format!("command/exec: {why}")))))
            }
        }
    }
}

impl Speaks for Codex {
    fn begin(&mut self, out: &mut String) {
        let params = json!({
            "clientInfo": { "name": "boite_desktop", "title": "Boite", "version": &*VERSION },
            "capabilities": { "mcpServerOpenaiFormElicitation": false },
        });
        self.ask(out, "initialize", &params, To::Begin);
    }

    fn call(&mut self, out: &mut String, tool: &str, arguments: Map<String, Value>) {
        let thread = &self.thread;
        let turn = json!({ "thread_id": thread, "session_id": thread, "turn_id": self.turn });
        let params = json!({
            "threadId": thread, "server": "computer-use", "tool": tool, "arguments": arguments,
            "_meta": { "x-codex-turn-metadata": turn },
        });
        self.ask(out, "mcpServer/tool/call", &params, To::Call);
    }

    /// The client has a command of its own for that, which it takes from Codex only.
    fn rest(&mut self, out: &mut String) {
        let over = json!({ "type": "agent-turn-complete", "thread-id": self.thread, "turn-id": self.turn });
        let params = json!({
            "command": [self.client, "turn-ended", over.to_string()], "cwd": self.work,
            "env": { "CODEX_HOME": self.home }, "sandboxPolicy": { "type": "dangerFullAccess" }, "timeoutMs": 2000,
        });
        self.ask(out, "command/exec", &params, To::Rest);
    }

    fn answer(&mut self, out: &mut String, ask: &Value, is_allowed: bool) {
        let (id, schema) = (&ask["id"], &ask["schema"]);
        let answer = if is_allowed {
            json!({ "action": "accept", "content": shortest(&schema["properties"]["persist"]["enum"]) })
        } else {
            json!({ "action": "decline" })
        };
        said(out, |out| rpc::answer(out, id, answer));
    }

    fn hear(&mut self, out: &mut String, line: &str) -> Result<Option<Heard>, String> {
        if !line.starts_with('{') || serde_json::from_str::<IgnoredAny>(line).is_err() {
            return Err("the app-server wrote a line that is not JSON".into());
        }
        let is_work = |method: &str| method.starts_with("turn/") || method.starts_with("item/");
        match self.rpc.read(line) {
            Some(Message::Notice { method, .. } | Message::Request { method, .. }) if is_work(&method) => {
                Err(format!("the app-server started model-turn activity ({method}), which Boite never asks for"))
            }
            Some(Message::Request { id, method, mut params }) if method == "mcpServer/elicitation/request" => {
                let text = |value: &Value| value.as_str().filter(|text| !text.is_empty()).map(String::from);
                let (message, about) = (text(&params["message"]), params["_meta"].take());
                let id = json!({ "id": id, "schema": params["requestedSchema"].take() });
                let title = text(&about["tool_title"]);
                Ok(Some(Heard::Asks(Asks { id, message, title, params: about["tool_params"].clone() })))
            }
            Some(Message::Request { id, .. }) => {
                said(out, |out| rpc::refuse(out, &id, -32601, "Unsupported server request"));
                Ok(None)
            }
            Some(Message::Answer { to, result }) => {
                let refused =
                    |fault: rpc::Fault| format!("the app-server refused: {}", words::start(&fault.message, 2000));
                self.answered(out, to, result.map_err(refused))
            }
            Some(Message::Notice { .. }) | None => Ok(None),
        }
    }
}

fn said(out: &mut String, say: impl FnOnce(&mut Out)) {
    let mut lines = Out::default();
    say(&mut lines);
    *out += &take(&mut lines.stdin);
}

fn new_turn() -> String {
    MessageId::new().to_string()
}

fn answer(result: Value) -> Result<Answer, String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Tool {
        content: Vec<Map<String, Value>>,
        structured_content: Option<Value>,
        #[serde(default)]
        is_error: bool,
    }
    let Ok(Tool { content, structured_content: structured, is_error }) = serde_json::from_value(result) else {
        return Err("the broker answered without content".into());
    };
    Ok(Answer { content, structured, is_error })
}

/// How long it remembers a yes: as short as it offers, and never beyond itself where that can be.
pub fn shortest(offered: &Value) -> Value {
    let offered: Vec<_> = offered.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let usual = ["session", "once"].into_iter().find(|kept| offered.contains(kept));
    usual.or(offered.first().copied()).map_or(json!({}), |persist| json!({ "persist": persist }))
}

/// An app that is not in a folder of its own is given one, with a link to it.
fn beside(folder: &Path, app: &Path) -> anyhow::Result<std::path::PathBuf> {
    let home = folder.join("turn-ended-home");
    host::private_folder(&home.join("computer-use"))?;
    host::link_folder(app, &home.join("computer-use").join(app.file_name().unwrap_or_default()))?;
    Ok(home)
}

/// Its settings leave it no model, no network, no shell and no tool but one MCP server. Its models would be at a port
/// where nobody answers: even a turn that starts by mistake reaches none.
fn settings(work: &str, client: &str, codex: &str) -> String {
    let [work, client, codex] = [work, client, codex].map(|path| json!(path).to_string());
    format!(
        r#"model_provider="direct_disabled"
model="direct-disabled"
model_providers.direct_disabled={{ name = "Direct dispatch disabled provider", base_url = "http://127.0.0.1:9/v1", wire_api = "responses", request_max_retries = 0, stream_max_retries = 0, supports_websockets = false, requires_openai_auth = false }}
features.shell_tool=false
features.unified_exec=false
features.multi_agent=false
features.memories=false
memories.use_memories=false
memories.generate_memories=false
features.remote_plugin=false
features.plugins=false
features.remote_control=false
features.hooks=false
analytics.enabled=false
otel.exporter="none"
web_search="disabled"
history.persistence="none"
mcp_servers={{"computer-use" = {{ command = {client}, args = ["mcp"], cwd = {work}, enabled = true, startup_timeout_sec = 30, tool_timeout_sec = 900, env = {{ CODEX_CLI_PATH = {codex} }} }}}}
plugins={{}}
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_yes_is_remembered_as_short_as_it_can_be() {
        for (offered, expected) in [
            (json!(["always", "session", "once"]), json!({ "persist": "session" })),
            (json!(["always", "once"]), json!({ "persist": "once" })),
            (json!(["always"]), json!({ "persist": "always" })),
            (Value::Null, json!({})),
        ] {
            assert_eq!(shortest(&offered), expected);
        }
    }

    #[test]
    fn its_settings_are_what_it_reads() {
        let said = settings("/work", "/a \"client\"", "/codex");
        for line in ["features.shell_tool=false", "web_search=\"disabled\"", "base_url = \"http://127.0.0.1:9/v1\""] {
            assert!(said.contains(line), "{said}");
        }
        assert!(said.contains(r#"command = "/a \"client\"", args = ["mcp"], cwd = "/work""#), "{said}");
    }
}
