//! Claude Code, over the `stream-json` lines and the control requests its own SDK speaks.
//!
//! What it writes is read in [`stream`], what it asks a person in [`asks`], why it failed in [`failure`].
//!
//! Every prompt carries a uuid, and the program says when it takes each one up. A steer that comes too late for the
//! running answer gets one of its own, so a turn ends with the first result that leaves no prompt waiting.

mod asks;
mod failure;
mod models;
mod stream;

use crate::{Background, Codec, Command, Event, Launch, Out, Outcome, Prompt, Session};
use api::{
    context::ContextMode,
    messages::Tool,
    threads::{PermissionMode, Phase},
    turns::Usage,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{collections::BTreeMap, env};

/// Boite has its own way to do what these do, or no screen for it.
const FORBIDDEN: &str = "Agent,Task,Workflow,ReportFindings,SendMessage,DesignSync,EnterWorktree,PushNotification";

/// An effort that is a word in the prompt rather than an option.
const ULTRATHINK: &str = "ultrathink";

pub fn launch(session: &Session) -> Launch {
    let mut args = session.args.clone();
    let mut say = |flags: &[&str]| args.extend(flags.iter().map(ToString::to_string));
    say(&["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"]);
    say(&["--include-partial-messages", "--thinking-display", "summarized", "--permission-prompt-tool", "stdio"]);
    if session.bare {
        say(&["--tools", "", "--strict-mcp-config", "--disable-slash-commands", "--setting-sources", ""]);
        say(&["--max-turns", "1"]);
    } else {
        say(&["--setting-sources", "user,project,local", "--disallowedTools", FORBIDDEN]);
    }
    if session.bare || session.private {
        say(&["--no-session-persistence"]);
    }
    // Without this flag, no later request can lift the permissions.
    say(&["--allow-dangerously-skip-permissions", "--permission-mode", mode(session.permission_mode)]);
    let mut settings = json!({ "autoMemoryEnabled": false, "fastMode": fast(session) });
    if let Some(context) = &session.context {
        if let Some(tools) = &context.tools {
            say(&["--tools", &tools.join(",")]);
        }
        if !context.mcp {
            say(&["--strict-mcp-config"]);
        }
        if !context.hooks {
            settings["disableAllHooks"] = true.into();
        }
    }
    say(&["--settings", &settings.to_string()]);
    if let Some(model) = &session.model {
        say(&["--model", name(model)]);
    }
    if let Some(level) = level(session) {
        say(&["--effort", level]);
    }
    if !session.servers.is_empty() {
        // The program puts its own variable there, which nobody else can read among its arguments.
        let headers = json!({ "Authorization": format!("Bearer ${{{}}}", api::agent::env::TOKEN) });
        let servers = session
            .servers
            .iter()
            .map(|server| (server.name.clone(), json!({ "type": "http", "url": server.url, "headers": headers })));
        let servers = servers.collect::<Map<_, _>>();
        say(&["--mcp-config", &json!({ "mcpServers": servers }).to_string()]);
    }
    if let Some(id) = &session.resume {
        say(&["--resume", id]);
        if let Some(at) = &session.resume_at {
            say(&["--resume-session-at", at, "--fork-session"]);
        }
    }
    // Boite may itself run inside a Claude Code session, and the program refuses to start in another.
    let inherited = env::vars_os().filter_map(|(name, _)| name.into_string().ok());
    let marks =
        inherited.filter(|name| name.starts_with("CLAUDE_CODE_") || name == "CLAUDECODE" || name == "CLAUDE_PID");
    let mut env = marks.map(|name| (name, None)).collect::<Vec<_>>();
    env.push(("CLAUDE_CODE_ENTRYPOINT".into(), Some("sdk-ts".into())));
    env.extend(session.home.clone().map(|home| ("CLAUDE_CONFIG_DIR".into(), Some(home))));
    if let Some(ContextMode { label, instructions, guides, .. }) = &session.context {
        let off = |kept: &bool, value: &str| (!kept).then(|| value.to_string());
        // The first two tell the hooks of a person that they may stay quiet.
        env.push(("BOITE_CONTEXT".into(), Some(label.clone())));
        env.push(("BOITE_GUIDES".into(), off(guides, "0")));
        env.push(("CLAUDE_CODE_DISABLE_CLAUDE_MDS".into(), off(instructions, "1")));
    }
    Launch { program: session.program.clone(), args, env }
}

/// The model as the program knows it, without the provider in front.
fn name(model: &str) -> &str {
    model.strip_prefix("claude/").unwrap_or(model)
}

fn level(session: &Session) -> Option<&str> {
    session.effort.as_deref().filter(|effort| *effort != ULTRATHINK)
}

fn fast(session: &Session) -> bool {
    session.speed.as_deref() == Some("fast")
}

fn mode(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::Default => "default",
        PermissionMode::AcceptEdits => "acceptEdits",
        PermissionMode::BypassPermissions | PermissionMode::Yolo => "bypassPermissions",
        PermissionMode::Plan => "plan",
        PermissionMode::DontAsk => "dontAsk",
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Claude {
    /// What the thread wants. The program leaves plan mode by itself, so it is told again before a prompt.
    mode: PermissionMode,
    running_mode: String,
    ultrathink: bool,
    session: Option<String>,
    /// The model it was told to use, under its full name.
    model: Option<String>,
    /// How full the window was at the last request, and how large it is.
    tokens: u64,
    window: Option<u64>,
    turn: Option<Turn>,
    message: stream::Message,
    asks: BTreeMap<String, asks::Asked>,
    /// Calls allowed for the rest of the conversation.
    always: Vec<(String, Value)>,
    background: Vec<Background>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Turn {
    /// Prompts it has not taken up yet.
    waiting: Vec<String>,
    /// It is answering one.
    busy: bool,
    interrupted: bool,
    calls: BTreeMap<String, Tool>,
    usage: Usage,
    progress: Option<(Phase, Option<String>)>,
    /// What the API refused last, in the program's word for it.
    refused: Option<String>,
    /// When the plan's limit resets, in milliseconds, if it was reached.
    resets_at: Option<i64>,
    /// The last thing its session keeps of this turn.
    last: Option<String>,
}

impl Claude {
    pub fn open(session: &Session, out: &mut Out) -> Self {
        request(
            out,
            &json!({
                "subtype": "initialize",
                "appendSystemPrompt": session.instructions,
                // What changes from one day or folder to the next goes in a message, so the prompt stays in the cache.
                "excludeDynamicSections": true,
                // Boite names its conversations itself: with a title, the program asks no model for one.
                "title": "Boite",
                // Where its own check of an action cannot run, a person decides instead of nobody.
                "askWhenAutoModeCannotCheck": true,
            }),
        );
        Self {
            mode: session.permission_mode,
            running_mode: mode(session.permission_mode).into(),
            ultrathink: session.effort.as_deref() == Some(ULTRATHINK),
            ..Self::default()
        }
    }

    fn prompt(&mut self, prompt: Prompt, out: &mut Out) {
        self.settle_mode(out);
        let (mut text, images) = prompt.split();
        if self.ultrathink {
            text = format!("{text} {ULTRATHINK}");
        }
        let mut content = vec![json!({ "type": "text", "text": text })];
        content.extend(images.into_iter().map(|(mime_type, data)| {
            json!({ "type": "image", "source": { "type": "base64", "media_type": mime_type, "data": data } })
        }));
        let id = uuid();
        out.send(&json!({ "type": "user", "uuid": id, "session_id": "", "parent_tool_use_id": null,
            "message": { "role": "user", "content": content } }));
        self.turn.get_or_insert_default().waiting.push(id);
    }

    fn settle_mode(&mut self, out: &mut Out) {
        let wanted = mode(self.mode);
        if self.running_mode != wanted {
            request(out, &json!({ "subtype": "set_permission_mode", "mode": wanted }));
            self.running_mode = wanted.into();
        }
    }

    fn progress(&mut self, phase: Phase, detail: Option<String>, out: &mut Out) {
        let Some(turn) = &mut self.turn else { return };
        let progress = Some((phase, detail.clone()));
        if turn.progress != progress {
            turn.progress = progress;
            out.event(Event::Progress { phase, detail });
        }
    }

    fn end(&mut self, outcome: Outcome, out: &mut Out) {
        if let Some(turn) = self.turn.take() {
            self.asks.clear();
            out.event(Event::Usage(turn.usage));
            out.event(Event::Done(outcome));
        }
    }
}

impl Codec for Claude {
    fn line(&mut self, line: &str, out: &mut Out) {
        // Anything else is the noise of a hook or a wrapper.
        if let Ok(line) = serde_json::from_str(line) {
            self.read(&line, out);
        }
    }

    fn command(&mut self, command: Command, out: &mut Out) {
        match command {
            Command::Prompt(prompt) | Command::Steer(prompt) => self.prompt(prompt, out),
            Command::Compact => self.prompt(Prompt { text: "/compact".into(), ..Prompt::default() }, out),
            Command::Interrupt => {
                if let Some(turn) = &mut self.turn {
                    turn.interrupted = true;
                    request(out, &json!({ "subtype": "interrupt", "cancel_queued": true }));
                }
            }
            Command::Answer { ask, reply } => self.answer(&ask, reply, out),
        }
    }

    fn adapt(&mut self, from: &Session, to: &Session, out: &mut Out) -> bool {
        let fixed = |session: &Session| Session {
            model: None,
            effort: None,
            speed: None,
            permission_mode: PermissionMode::Default,
            ..session.clone()
        };
        if fixed(from) != fixed(to) || (from.model != to.model && to.model.is_none()) {
            return false;
        }
        if let Some(model) = to.model.as_ref().filter(|_| from.model != to.model) {
            request(out, &json!({ "subtype": "set_model", "model": name(model) }));
        }
        if (level(from), fast(from)) != (level(to), fast(to)) {
            // `null` gives the choice back to the program.
            let settings = json!({ "effortLevel": level(to), "fastMode": fast(to) });
            request(out, &json!({ "subtype": "apply_flag_settings", "settings": settings }));
        }
        self.ultrathink = to.effort.as_deref() == Some(ULTRATHINK);
        if from.permission_mode != to.permission_mode {
            self.always.clear();
            self.mode = to.permission_mode;
            self.settle_mode(out);
        }
        true
    }

    fn save(&self) -> Value {
        serde_json::to_value(self).expect("the state serialises")
    }
}

fn request(out: &mut Out, request: &Value) {
    out.send(&json!({ "type": "control_request", "request_id": uuid(), "request": request }));
}

/// Never the same twice in a conversation, even from another process: the program drops a prompt it has seen before.
fn uuid() -> String {
    let id = api::random::<32>("").map(|letter| char::from(b"0123456789abcdef"[usize::from(letter % 16)]));
    let part = |range: std::ops::Range<usize>| id[range].iter().collect::<String>();
    format!("{}-{}-4{}-a{}-{}", part(0..8), part(8..12), part(13..16), part(17..20), part(20..32))
}

#[cfg(test)]
mod tests;
