//! What Claude Code starts with: its arguments, its settings and its variables.

use super::{Limit, fast, level, mode, name};
use crate::{Launch, Session};
use api::context::ContextMode;
use serde_json::{Map, json};
use std::env;

/// Boite has its own way to do what these do, or no screen for it.
const FORBIDDEN: &str = "Agent,Task,Workflow,ReportFindings,SendMessage,DesignSync,EnterWorktree,PushNotification";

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
    if let Some(Ok(limit)) = Limit::of(session) {
        settings["autoCompactEnabled"] = true.into();
        settings["autoCompactWindow"] = limit.window.into();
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
    Launch { program: session.program.clone(), args, env }
}

/// Whether the program starts with a part of what the person set up.
fn keeps(session: &Session, part: fn(&ContextMode) -> bool) -> bool {
    !session.mochi && session.context.as_ref().is_none_or(part)
}
