//! Claude Code, over the `stream-json` lines and the control requests its own SDK speaks.
//!
//! What it writes is read in [`stream`], the answer of its model in [`message`], what it says of itself in [`notices`],
//! what it asks a person in [`asks`], why it failed in [`failure`].
//!
//! Every prompt carries a uuid, and the program says when it takes each one up. A steer that comes too late for the
//! running answer gets one of its own, so a turn ends with the first result that leaves no prompt waiting.

mod asks;
mod failure;
mod hooks;
mod message;
mod models;
mod notices;
mod past;
mod pictures;
mod stream;

use crate::{Background, Codec, Command, Event, Launch, Out, Outcome, Prompt, Session, uuid};
use api::{
    context::ContextMode,
    messages::Tool,
    threads::{PermissionMode, Phase},
    turns::Usage,
};
pub use models::start;
pub use past::File;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{collections::BTreeMap, env, mem::take, time::Duration};

/// Boite has its own way to do what these do, or no screen for it.
const FORBIDDEN: &str = "Agent,Task,Workflow,ReportFindings,SendMessage,DesignSync,EnterWorktree,PushNotification";

/// The efforts it has an option for.
const LEVELS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// An effort that is a word in the prompt rather than an option.
const ULTRATHINK: &str = "ultrathink";
/// How long it has to say that it began. It waits a third of that for a server of tools that never answers.
const BEGINS: Duration = Duration::from_secs(90);

pub fn launch(session: &Session) -> Launch {
    let mut args = session.args.clone();
    let mut say = |flags: &[&str]| args.extend(flags.iter().map(ToString::to_string));
    say(&["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"]);
    say(&["--include-partial-messages", "--thinking-display", "summarized", "--permission-prompt-tool", "stdio"]);
    say(&["--include-hook-events"]);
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
    }
    if !keeps(session, |context| context.hooks) {
        settings["disableAllHooks"] = true.into();
    }
    // A mochi reads nothing that the person wrote for their own conversations. What an administrator did stays, which no
    // pattern leaves out.
    let left_out = if session.mochi { vec!["**".to_string()] } else { session.repeated.clone() };
    if !left_out.is_empty() {
        settings["claudeMdExcludes"] = left_out.into();
    }
    if session.mochi {
        settings["outputStyle"] = "default".into();
    }
    if let Some(window) = window(session) {
        settings["autoCompactEnabled"] = true.into();
        settings["autoCompactWindow"] = window.into();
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
    if let Some(ContextMode { label, guides, .. }) = &session.context {
        // They tell the hooks of a person that they may stay quiet.
        env.push(("BOITE_CONTEXT".into(), Some(label.clone())));
        env.push(("BOITE_GUIDES".into(), (!guides).then(|| "0".into())));
    }
    if session.context.as_ref().is_some_and(|context| !context.instructions) {
        env.push(("CLAUDE_CODE_DISABLE_CLAUDE_MDS".into(), Some("1".into())));
    }
    if session.sums_up {
        env.push(("CLAUDE_CODE_EMIT_TOOL_USE_SUMMARIES".into(), Some("1".into())));
    }
    if session.is_brief {
        // In a long turn it would ask the model for a word about where it is.
        env.push(("CLAUDE_CODE_SILENT_TURN_REMINDER".into(), Some("0".into())));
    }
    Launch { program: session.program.clone(), args, env, ..Launch::default() }
}

/// Whether the program starts with a part of what the person set up.
fn keeps(session: &Session, part: fn(&ContextMode) -> bool) -> bool {
    !session.mochi && session.context.as_ref().is_none_or(part)
}

/// The model as the program knows it, without the provider in front.
fn name(model: &str) -> &str {
    model.strip_prefix("claude/").filter(|name| name.starts_with("claude-") && !name.contains('/')).unwrap_or(model)
}

fn level(session: &Session) -> Option<&str> {
    session.effort.as_deref().filter(|effort| LEVELS.contains(effort))
}

fn fast(session: &Session) -> bool {
    session.speed.as_deref() == Some("fast")
}

/// The window it has to believe in to sum up at the limit of the person. It goes by no limit of its own words, and keeps
/// this much of a window free for the summary, whichever the model (2.1.355).
fn window(session: &Session) -> Option<u64> {
    const FREE: u64 = 33_000;
    session.limit().map(|limit| limit + FREE).filter(|window| (100_000..=1_000_000).contains(window))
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
    /// The model it was told to use, and the one that it uses, under its full name.
    asked: Option<String>,
    model: Option<String>,
    /// It uses another one since the first refused something.
    is_elsewhere: bool,
    /// It was to go back to a place in its conversation, and has not said anything since.
    is_cut: bool,
    /// How full the window was at the last request, and how large it is.
    tokens: u64,
    window: Option<u64>,
    turn: Option<Turn>,
    message: message::Message,
    asks: BTreeMap<String, asks::Asked>,
    background: Vec<Background>,
    /// What a summary has to keep.
    focus: Option<String>,
    /// The folder that its answers may show pictures from.
    pictures_from: Option<String>,
    /// What it asked to be woken with, which the core knows too.
    wakes: Vec<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Turn {
    /// Prompts it has not taken up yet.
    waiting: Vec<String>,
    /// It is answering one.
    busy: bool,
    interrupted: bool,
    missed_a_picture: bool,
    calls: BTreeMap<String, Tool>,
    usage: Usage,
    progress: Option<(Phase, Option<String>)>,
    /// What the API refused last.
    refused: Option<failure::Refused>,
    limits: failure::Limits,
    /// The answers that a model declined to give, which another one may take over.
    declined: Vec<String>,
    /// The last thing its session keeps of this turn.
    last: Option<String>,
}

impl Claude {
    pub fn open(session: &Session, out: &mut Out) -> Self {
        let mut asked = json!({
            "subtype": "initialize",
            "appendSystemPrompt": session.instructions,
            // What changes from one day or folder to the next goes in a message, so the prompt stays in the cache.
            "excludeDynamicSections": true,
            // Where its own check of an action cannot run, a person decides instead of nobody.
            "askWhenAutoModeCannotCheck": true,
            "hooks": hooks::OURS.iter().map(|hook| hook.asked()).collect::<Map<_, _>>(),
        });
        // Boite names its conversations itself: with a title, the program asks no model for one.
        if session.resume.is_none() {
            asked["title"] = Some(&*session.title).filter(|title| !title.is_empty()).unwrap_or("Boite").into();
        }
        if session.suggests {
            asked["promptSuggestions"] = true.into();
        }
        if session.mochi {
            asked["skills"] = json!([]);
        }
        request(out, &asked);
        Self {
            mode: session.permission_mode,
            running_mode: mode(session.permission_mode).into(),
            ultrathink: session.effort.as_deref() == Some(ULTRATHINK),
            asked: session.asked_model().map(String::from),
            is_cut: session.resume_at.is_some(),
            focus: session.focus().map(String::from),
            pictures_from: session.attaches.then(|| session.cwd.clone()),
            ..Self::default()
        }
    }

    fn prompt(&mut self, prompt: Prompt, out: &mut Out) {
        self.settle_mode(out);
        if take(&mut self.is_elsewhere) {
            request(out, &json!({ "subtype": "set_model", "model": self.asked.as_deref().map(name) }));
        }
        let (mut text, images) = prompt.split();
        if self.ultrathink {
            text = format!("{text} {ULTRATHINK}");
        }
        let mut content = vec![json!({ "type": "text", "text": text })];
        content.extend(images.into_iter().map(|(mime_type, data)| {
            json!({ "type": "image", "source": { "type": "base64", "media_type": mime_type, "data": data } })
        }));
        let id = uuid('4');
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

    /// Until the hooks of its start have run it holds back every request, and has no conversation to lose either.
    fn hears(&self) -> bool {
        self.session.is_some()
    }

    fn adapt(&mut self, from: &Session, to: &Session, out: &mut Out) -> bool {
        // What it left running is worth more than a new limit, or than the fast mode at once.
        let is_free = self.background.is_empty();
        let limit = |session: &Session| session.limit().filter(|_| is_free);
        let fixed = |session: &Session| Session {
            compaction: None,
            model: None,
            effort: None,
            speed: None,
            permission_mode: PermissionMode::Default,
            ..session.clone()
        };
        // The program takes the fast mode for sure only when it starts.
        let speeds_up = is_free && fast(to) && !fast(from);
        if fixed(from) != fixed(to)
            || limit(from) != limit(to)
            || speeds_up
            || (from.model != to.model && to.model.is_none())
        {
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
        self.asked = to.asked_model().map(String::from);
        self.focus = to.focus().map(String::from);
        if from.permission_mode != to.permission_mode {
            self.allow(to.permission_mode, out);
        }
        true
    }

    /// It says what the API refused before the line that ends the turn, and may die between the two.
    fn dies(&mut self, out: &mut Out) {
        if let Some(Turn { refused: Some(refused), limits, .. }) = &self.turn {
            let model = self.asked.as_deref().unwrap_or_default();
            let outcome = failure::outcome(Some(refused), &Value::Null, limits, model);
            self.end(outcome, out);
        }
    }

    /// One that sums up its conversation first has begun, however long that takes.
    fn unanswered(&self) -> Option<(String, Duration)> {
        let phase = self.turn.as_ref().and_then(|turn| turn.progress.as_ref());
        let sums_up = matches!(phase, Some((Phase::Compacting, _)));
        (!self.hears() && !sums_up).then(|| ("Claude Code did not start".into(), BEGINS))
    }

    /// It reads its flags before each request. A word of the prompt cannot be taken back, and nothing but a new turn
    /// makes it fast.
    fn retune(&mut self, from: &Session, to: &Session, out: &mut Out) {
        if from.effort != to.effort && to.effort.as_deref() != Some(ULTRATHINK) {
            request(out, &json!({ "subtype": "apply_flag_settings", "settings": { "effortLevel": level(to) } }));
            out.event(Event::Effort(to.effort.clone()));
        }
        if from.speed != to.speed && !fast(to) {
            request(out, &json!({ "subtype": "apply_flag_settings", "settings": { "fastMode": false } }));
            out.event(Event::Speed(to.speed.clone()));
        }
    }

    fn allow(&mut self, mode: PermissionMode, out: &mut Out) -> bool {
        self.mode = mode;
        self.settle_mode(out);
        true
    }

    fn save(&self) -> Value {
        serde_json::to_value(self).expect("the state serialises")
    }
}

fn request(out: &mut Out, request: &Value) {
    out.send(&json!({ "type": "control_request", "request_id": uuid('4'), "request": request }));
}

#[cfg(test)]
mod tests;
