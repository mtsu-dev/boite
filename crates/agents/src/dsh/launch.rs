//! How dsh is started: on its SDK profile, with a patch of Boite over it.
//!
//! The patch leaves it one model, at the address of the core, and none of its own ways to the internet or to another
//! agent. Two modules come with it: the server that Boite speaks to, and the one that sums a conversation up.

use super::{ROUTE, WINDOW};
use crate::{Env, Launch, Session};
use api::{
    agent::env::{PASS, TOKEN},
    threads::PermissionMode,
};
use serde_json::{Value, json};
use std::path::Path;

/// Who serves the model, and what that one is called.
pub(super) const VENDOR: &str = "douane";
const NAME: &str = "DeepSeek V4.1 Flash";
/// The variable it takes the key of the gateway from. The core has the real one.
const KEY: &str = "DSH_RELAY_KEY";
/// How full a conversation gets when nobody says, and how much of that stays as it was said.
const FULL: f64 = 0.8;
const KEPT: f64 = 0.2;

const MODULES: [(&str, &str); 2] =
    [("sdk.mjs", include_str!("sdk.mjs")), ("compaction.mjs", include_str!("compaction.mjs"))];

/// What it has of its own that Boite has too, or that goes around the gateway.
const OFF: [&str; 14] = [
    "llm-deepseek",
    "llm-deepseek-account",
    "web-search-deepseek",
    "web-deepseek-api",
    "session-telemetry-otel",
    "session-log-deepseek",
    "tool-plugin-manager",
    "tool-cordis",
    "tool-subagent",
    "tool-subagent-fork",
    "tool-subagent-control",
    "tool-agent-team",
    "tool-workflow",
    "tool-schedule",
];
/// What the person wrote for every conversation.
const WRITTEN: [&str; 2] = ["agent-instructions", "tool-skill"];

/// What it may do, under a name that the patch gives its rules.
pub(super) fn preset(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::Default | PermissionMode::Plan => "read-only",
        PermissionMode::AcceptEdits => "workspace-write",
        PermissionMode::DontAsk => "workspace-no-approval",
        PermissionMode::BypassPermissions | PermissionMode::Yolo => "danger-full-access",
    }
}

pub fn launch(session: &Session) -> Launch {
    let path = |name: &str| Path::new(&session.additions).join(name).to_string_lossy().into_owned();
    let patch = path("cordis.patch.yml");
    let mut args = session.args.clone();
    args.extend(["--profile", "sdk", "--patch", &patch].map(String::from));
    let mut files = vec![(patch, patched(session, path).to_string())];
    files.extend(MODULES.map(|(name, code)| (path(name), code.into())));
    Launch { program: session.program.clone(), args, env: env(session), files }
}

fn env(session: &Session) -> Env {
    let home = session.home.as_deref().unwrap_or_default();
    let sandbox = match preset(session.permission_mode) {
        "workspace-no-approval" => "workspace-write",
        preset => preset,
    };
    let folders = ["HOME", "USERPROFILE", "DSH_HOME"].map(|name| (name, home));
    let scratch = ["TMPDIR", "TMP", "TEMP"].map(|name| (name, &*session.additions));
    let rest = [
        ("DSH_TELEMETRY_MODE", "OFF"),
        (KEY, "local"),
        // Its shell has no variable with KEY, PASSWORD, SECRET or TOKEN in its name, and `boite` needs that one there.
        (PASS, crate::TOKEN),
        ("DSH_PRIMARY_RUNTIME", ""),
        ("TERM", "dumb"),
        ("DSH_PERMISSION_MODE", sandbox),
    ];
    let set = folders.into_iter().chain(scratch).chain(rest);
    let mut env: Env = set.map(|(name, value)| (name.into(), Some(value.into()))).collect();
    env.extend(session.private.then(|| ("BOITE_PRIVATE".into(), Some("1".into()))));
    let rules = session.compaction.as_ref().filter(|rules| rules.background || rules.summary.is_some());
    env.extend(rules.map(|rules| ("BOITE_COMPACTION".into(), Some(rules.told().to_string()))));
    env
}

/// The rows that differ from the profile of the SDK, by their names there.
fn patched(session: &Session, path: impl Fn(&str) -> String) -> Value {
    let context = session.context.as_ref();
    let mut rows = vec![];
    if let Some(allow) = context.and_then(|context| context.tools.as_ref()) {
        rows.push(json!({ "id": "tool-registry-native", "config": { "allow": allow } }));
    }
    let is_untold = session.mochi || context.is_some_and(|context| !context.instructions);
    let off = OFF.iter().chain(WRITTEN.iter().filter(|_| is_untold)).chain(&["sdk-jsonrpc-server", "compaction-basic"]);
    // It writes what was said beside the conversation, where nobody takes it away again.
    let off = off.chain(session.private.then_some(&"session-projection-cache"));
    rows.extend(off.map(|id| json!({ "id": id, "disabled": true })));
    rows.push(json!({ "id": "llm-pi-ai", "config": { "providers": { VENDOR: model(session) } } }));
    rows.push(json!({ "id": "agent-default-model", "config": { "provider": VENDOR, "model": ROUTE } }));
    // It puts the variable there itself.
    let headers = json!({ "Authorization": format!("Bearer ${{credential:{TOKEN}}}") });
    let server = |url: &str| json!({ "transport": "streamable-http", "url": url, "headers": headers });
    let servers: serde_json::Map<_, _> =
        session.servers.iter().map(|known| (known.name.clone(), server(&known.url))).collect();
    rows.push(json!({ "id": "mcp-manager", "config": { "servers": servers } }));
    let is_free = ["workspace-no-approval", "danger-full-access"].contains(&preset(session.permission_mode));
    rows.push(json!({ "id": "approval", "config": { "policy": if is_free { "never" } else { "ask" } } }));
    let rule = |sandbox: &str, approval: &str| json!({ "sandbox": sandbox, "approval": approval });
    rows.push(json!({ "id": "permission", "config": { "presets": {
        "read-only": rule("read-only", "ask"),
        "workspace-write": rule("workspace-write", "ask"),
        "workspace-no-approval": rule("workspace-write", "never"),
        "danger-full-access": rule("danger-full-access", "never"),
    } } }));
    rows.push(json!({ "insert": added(session, path) }));
    rows.into()
}

fn model(session: &Session) -> Value {
    let efforts = json!({ "off": null, "low": "low", "high": "high", "max": "max" });
    json!({
        "displayName": "DeepSeek via Douane", "apiKeyEnv": KEY, "api": "openai-completions",
        "baseURL": session.relay, "reasoning": "max", "defaultContextWindow": WINDOW, "defaultMaxTokens": 128_000,
        "models": [{ "id": ROUTE, "name": NAME, "input": ["text", "image"],
            "compat": { "thinkingFormat": "deepseek" }, "reasoningEfforts": efforts }],
    })
}

/// The modules: those that run the hooks of the person, then the ones of Boite.
fn added(session: &Session, path: impl Fn(&str) -> String) -> Vec<Value> {
    let bridge = |bridge: &crate::Bridge| json!({ "id": bridge.name, "name": bridge.module, "config": { "configPath": bridge.rules } });
    let mut rows: Vec<Value> = session.bridges.iter().map(bridge).collect();
    let tokens = session.limit();
    let full = tokens.map_or(FULL, |tokens| (tokens as f64 / WINDOW as f64).min(1.0));
    rows.push(json!({ "id": "boite-sdk", "inject": ["sdkAppStartup", "loader"], "name": address(&path("sdk.mjs")),
        "config": { "maxTokensAsSuccess": false, "startupWaitMs": 5000 } }));
    rows.push(json!({ "id": "boite-compaction", "name": address(&path("compaction.mjs")),
        "config": { "thresholdRatio": full, "retainRatio": full * KEPT } }));
    rows
}

/// A path as a module is named.
pub fn address(path: &str) -> String {
    let mut address = String::from("file://");
    for byte in path.replace('\\', "/").bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' | b':' => {
                address.push(byte.into())
            }
            _ => address += &format!("%{byte:02X}"),
        }
    }
    address
}
