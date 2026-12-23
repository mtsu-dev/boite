//! What Boite sets in Codex, over what the person set up. Codex froze the keys that its command line takes, so only
//! what it reads before there is a conversation goes there.

use super::Codex;
use crate::{Launch, Session};
use api::threads::PermissionMode;
use serde_json::{Value, json};

/// What brings the tools of others. An answer apart does without, and Codex fetches its catalogue of plugins as it
/// starts, before any conversation: these two cannot wait for the [settings](Codex::settings) of one.
pub(super) const PLUGINS: [&str; 4] = ["--config", "features.plugins=false", "--config", "features.apps=false"];

pub fn launch(session: &Session) -> Launch {
    let more = if session.bare { &PLUGINS[..] } else { &[] };
    let args = session.args.iter().cloned().chain(more.iter().map(ToString::to_string)).collect();
    Launch { program: session.program.clone(), args, env: vec![] }
}

impl Codex {
    /// What the conversation opens with.
    pub(super) fn settings(&self) -> Value {
        // Subagents are conversations of Boite, so Codex's own stay off.
        let mut set = json!({ "features.multi_agent": false, "features.multi_agent_v2": false });
        if self.release >= 145 {
            // Its newest models have them whatever the features say. An older Codex takes this for the name of a role,
            // and does not open the conversation.
            set["agents.enabled"] = json!(false);
        }
        if self.session.bare {
            for tool in ["shell_tool", "view_image", "goals", "hooks"] {
                set[format!("features.{tool}")] = json!(false);
            }
            set["mcp_servers"] = self.servers_off.clone();
            set["project_doc_max_bytes"] = json!(0);
            set["web_search"] = json!("disabled");
            return set;
        }
        if self.session.mochi {
            set["features.hooks"] = json!(false);
            set["project_doc_max_bytes"] = json!(0);
        }
        set["tools.update_plan.enabled"] = json!(true);
        if !self.has_grace {
            // Codex leaves out the servers that are not up by then, and a cold `npx` takes a while.
            set["mcp_optional_startup_grace_ms"] = json!(10_000);
        }
        for server in &self.session.servers {
            set[format!("mcp_servers.{}", server.name)] =
                json!({ "url": server.url, "bearer_token_env_var": api::agent::env::TOKEN });
        }
        set
    }
}

/// The `179` of `boite/0.179.0 (Linux; x86_64)`. A Codex that does not say, or that was built from its source and says
/// 0, is as new as can be.
pub(super) fn release(hello: &Value) -> u32 {
    let version = hello["userAgent"].as_str().and_then(|agent| agent.split_once('/')?.1.strip_prefix("0."));
    let number = version.and_then(|version| version.split('.').next()?.parse().ok());
    number.filter(|number| *number > 0).unwrap_or(u32::MAX)
}

/// When Codex asks, and what it can touch without asking.
pub(super) fn policy(mode: PermissionMode) -> (&'static str, &'static str) {
    match mode {
        PermissionMode::Default | PermissionMode::AcceptEdits => ("on-request", "workspace-write"),
        PermissionMode::Plan => ("never", "read-only"),
        PermissionMode::BypassPermissions | PermissionMode::Yolo | PermissionMode::DontAsk => {
            ("never", "danger-full-access")
        }
    }
}
