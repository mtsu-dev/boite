//! What Boite sets in Codex, over what the person set up. Codex froze the keys that its command line takes, so only
//! what it reads before there is a conversation goes there.

use super::Codex;
use crate::{Launch, Server, Session};
use api::threads::PermissionMode;
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// What brings the tools of others. A conversation without them does not want its catalogue of plugins either, which
/// Codex fetches as it starts, before any conversation: these two cannot wait for the [settings](Codex::settings) of one.
pub(super) const PLUGINS: [&str; 4] = ["--config", "features.plugins=false", "--config", "features.apps=false"];
/// The skills that come with Codex. It lists them outside any conversation.
pub(super) const OWN_SKILLS: [&str; 2] = ["--config", "skills.bundled.enabled=false"];
/// The tools that Codex can go without. It has no list of them by name, only a switch for each.
const TOOLS: [&str; 7] = [
    "browser_use",
    "browser_use_external",
    "computer_use",
    "in_app_browser",
    "image_generation",
    "view_image",
    "memories",
];

pub fn launch(session: &Session) -> Launch {
    let mut ours: Vec<&str> = vec![];
    if session.bare || session.lacks(|context| context.mcp) {
        ours.extend(PLUGINS);
    }
    if session.lacks(|context| context.instructions) {
        ours.extend(OWN_SKILLS);
    }
    let off = switched_on(&session.args).into_iter().filter(|name| ours.contains(&&*format!("features.{name}=false")));
    let off = off.flat_map(|name| ["--disable".into(), name]).collect::<Vec<String>>();
    let ours = ours.iter().map(ToString::to_string);
    let args = session.args.iter().cloned().chain(ours).chain(off).collect();
    Launch { program: session.program.clone(), args, ..Launch::default() }
}

/// What the arguments of the person turn on with `--enable`, which Codex applies after every `--config`, wherever it
/// stands. Only `--disable` comes after that, and an older Codex does not start with one of a name it does not know: it
/// is for those alone.
fn switched_on(args: &[String]) -> BTreeSet<String> {
    let after = args.windows(2).filter(|pair| pair[0] == "--enable").map(|pair| &*pair[1]);
    after.chain(args.iter().filter_map(|arg| arg.strip_prefix("--enable="))).map(String::from).collect()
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
            set["mcp_servers"] = self.servers_off();
            set["project_doc_max_bytes"] = json!(0);
            set["web_search"] = json!("disabled");
            return set;
        }
        // Without it the effort of a turn that runs is fixed. An older Codex warns that it does not know it.
        set["features.step_model_switching"] = json!(true);
        set["tools.update_plan.enabled"] = json!(true);
        if !self.has_grace {
            // Codex leaves out the servers that are not up by then, and a cold `npx` takes a while.
            set["mcp_optional_startup_grace_ms"] = json!(10_000);
        }
        self.leave_out(&mut set);
        self.make_room(&mut set);
        set
    }

    /// What the conversation goes without. The instructions of the person that are no part of a project have no switch.
    fn leave_out(&self, set: &mut Value) {
        let Session { context, mochi, servers, .. } = &self.session;
        let reads_none = self.session.lacks(|context| context.instructions);
        if !self.runs_hooks() {
            set["features.hooks"] = json!(false);
        }
        if *mochi || reads_none {
            set["project_doc_max_bytes"] = json!(0);
        }
        if reads_none {
            set["skills.include_instructions"] = json!(false);
            set["features.skip_host_skill_discovery"] = json!(true);
        }
        let is_light = context.as_ref().is_some_and(|context| {
            context.tools.as_ref().is_some_and(Vec::is_empty) || context.partly.iter().any(|part| part == "tools")
        });
        if is_light {
            set["web_search"] = json!("disabled");
            for tool in TOOLS {
                set[format!("features.{tool}")] = json!(false);
            }
        }
        // They are added to those of the person: one of the same name would change theirs.
        let mut set_up = if self.session.lacks(|context| context.mcp) { self.servers_off() } else { json!({}) };
        let mut taken = self.servers.keys().cloned().collect::<BTreeSet<_>>();
        for Server { name, url, .. } in servers {
            let others = (2..).map(|number| format!("{name}-{number}"));
            let free = [name.clone()].into_iter().chain(others).find(|name| !taken.contains(name));
            let free = free.expect("there always is another number");
            set_up[&free] = json!({ "url": url, "bearer_token_env_var": api::agent::env::TOKEN, "enabled": true });
            taken.insert(free);
        }
        // Whole, for a name can have a point in it.
        if set_up.as_object().is_some_and(|servers| !servers.is_empty()) {
            set["mcp_servers"] = set_up;
        }
    }

    /// Whether the hooks of the person run here.
    pub(super) fn runs_hooks(&self) -> bool {
        !self.session.bare && !self.session.mochi && !self.session.lacks(|context| context.hooks)
    }

    /// The person's servers that are on, each turned off.
    pub(super) fn servers_off(&self) -> Value {
        let on = self.servers.iter().filter(|(_, is_on)| **is_on);
        on.map(|(name, _)| (name.clone(), json!({ "enabled": false }))).collect()
    }

    /// When Codex sums up the conversation by itself. It reads this once, as the conversation opens.
    fn make_room(&self, set: &mut Value) {
        let Some(rules) = &self.session.compaction else { return };
        if let Some(tokens) = rules.tokens {
            set["model_auto_compact_token_limit"] = json!(tokens);
        }
        // An older Codex knows a plain switch by that name at most, and does not open a conversation that says more.
        if let Some(percent) = rules.starts_at.filter(|_| self.release >= 163) {
            set["features.async_compaction.enabled"] = json!(true);
            set["features.async_compaction.model_async_compact_threshold_percent"] = json!(percent);
            set["suppress_unstable_features_warning"] = json!(true);
        }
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
