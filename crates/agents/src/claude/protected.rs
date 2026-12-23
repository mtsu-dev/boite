//! Claude Code, held in: no tool of its own, no setting, plugin, skill or hook of anybody, and the one server.

use crate::{Launch, Session, protected::names};
use serde_json::{Value, json};

/// Its own tools, refused again in case one is there whatever it was started with.
const OWN: [&str; 11] =
    ["Read", "Edit", "Write", "Bash", "NotebookEdit", "WebFetch", "WebSearch", "Agent", "Task", "Workflow", "Skill"];

pub fn dress(session: &Session, launch: &mut Launch) {
    let args = &mut launch.args;
    let mut settings =
        take(args, "--settings").and_then(|set| serde_json::from_str::<Value>(&set).ok()).unwrap_or(json!({}));
    settings["disableAllHooks"] = json!(true);
    settings["autoMemoryEnabled"] = json!(false);
    settings["permissions"] = json!({ "deny": OWN });
    for flag in ["--tools", "--setting-sources", "--allowedTools"] {
        take(args, flag);
    }
    args.retain(|arg| arg != "--strict-mcp-config" && arg != "--disable-slash-commands");
    let allowed = names(session, "__").iter().map(|name| format!("mcp__{name}")).collect::<Vec<_>>().join(",");
    let settings = settings.to_string();
    let held = ["--settings", &settings, "--tools", "", "--setting-sources", "", "--allowedTools", &allowed];
    args.extend(held.iter().chain(&["--strict-mcp-config", "--disable-slash-commands"]).map(ToString::to_string));
    launch.env.push(("CLAUDE_CODE_DISABLE_CLAUDE_MDS".into(), Some("1".into())));
}

/// Takes a flag out, with what it was set to.
fn take(args: &mut Vec<String>, flag: &str) -> Option<String> {
    let at = args.iter().position(|arg| arg == flag)?;
    args.remove(at);
    (at < args.len()).then(|| args.remove(at))
}

#[cfg(test)]
mod tests {
    use crate::{Machine, Protected, Protocol, Session, protected};
    use std::{collections::HashMap, path::Path};

    #[test]
    fn nothing_of_its_own_is_left() {
        let held = Protected { edition: "one".into(), folder: "/room".into(), tools: true };
        let session = Session { program: "claude".into(), protected: Some(held), ..Session::default() };
        let mut launch = Protocol::Claude.launch(&session);
        let machine = Machine { home: Path::new("/home/a"), token: "t", read: &|_| None, vars: &HashMap::new() };
        protected::dress(Protocol::Claude, &session, &mut launch, &machine).unwrap();
        let after = |flag: &str| {
            let found: Vec<_> =
                launch.args.windows(2).filter(|pair| pair[0] == flag).map(|pair| pair[1].as_str()).collect();
            assert_eq!(found.len(), 1, "{flag}: {:?}", launch.args);
            found[0].to_string()
        };
        assert_eq!((after("--tools"), after("--setting-sources")), (String::new(), String::new()));
        assert_eq!(after("--allowedTools"), "mcp__boite_protected__boite_exec,mcp__boite_protected__boite_commit");
        let settings: serde_json::Value = serde_json::from_str(&after("--settings")).unwrap();
        assert!(settings["disableAllHooks"] == true && settings["permissions"]["deny"][3] == "Bash", "{settings}");
        assert!(launch.args.contains(&"--strict-mcp-config".into()));
        assert!(launch.env.contains(&("NODE_OPTIONS".into(), None)));
    }
}
