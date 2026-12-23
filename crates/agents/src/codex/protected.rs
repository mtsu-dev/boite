//! Codex, held in: every feature that acts is off, it may read nothing of the disk and reach nothing, and none of the
//! person's servers is started. The tools it has are those of the one server of Boite.

use crate::{Launch, Protected, Server, protected::SERVER};
use serde_json::{Value, json};

/// All that runs, looks or remembers by itself.
const OFF: [&str; 18] = [
    "shell_tool",
    "shell_snapshot",
    "hooks",
    "plugins",
    "apps",
    "browser_use",
    "browser_use_external",
    "computer_use",
    "in_app_browser",
    "view_image",
    "image_generation",
    "code_mode",
    "code_mode_host",
    "multi_agent",
    "multi_agent_v2",
    "request_permissions_tool",
    "exec_permission_approvals",
    "memories",
];
const SET: [&str; 7] = [
    "features.skip_host_skill_discovery=true",
    "project_doc_max_bytes=0",
    "web_search=\"disabled\"",
    "allow_login_shell=false",
    "shell_environment_policy.inherit=\"none\"",
    "shell_environment_policy.set={}",
    "notify=[]",
];

/// What the process starts with. A setting that this Codex does not know ends it, rather than being left out.
pub fn dress(launch: &mut Launch) {
    let off = OFF.iter().map(|feature| format!("features.{feature}=false"));
    launch.args.push("--strict-config".into());
    launch.args.extend(off.chain(SET.map(String::from)).flat_map(|set| ["--config".into(), set]));
}

/// What its conversation opens with, over what `thread` asks for already.
pub(super) fn hold(held: &Protected, servers: &[Server], servers_off: &Value, thread: &mut Value) {
    let profile = format!("boite_protected_{}", held.edition);
    let mut known = servers_off.clone();
    if !known.is_object() {
        known = json!({});
    }
    for server in servers.iter().filter(|server| server.name == SERVER) {
        known[&server.name] = json!({ "url": server.url, "bearer_token_env_var": api::agent::env::TOKEN,
            "required": true, "default_tools_approval_mode": "approve", "tool_timeout_sec": 86400 });
    }
    thread["config"] = json!({
        "permissions": { &profile: { "filesystem": { ":root": "deny" }, "network": { "enabled": false } } },
        "mcp_servers": known,
        "features.multi_agent": false,
        "features.multi_agent_v2": false,
        "agents.enabled": false,
        "project_doc_max_bytes": 0,
        "web_search": "disabled",
    });
    thread["permissions"] = json!(profile);
    // Without a place to work in, it has no command to run either.
    thread["environments"] = json!([]);
    if let Some(thread) = thread.as_object_mut() {
        thread.remove("sandbox");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_opens_with_our_server_alone() {
        let held = Protected { edition: "one".into(), folder: "/held".into(), tools: true };
        let server = |name: &str| Server { name: name.into(), url: format!("http://here/{name}"), edition: 0 };
        let off = json!({ "mine": { "enabled": false } });
        let mut thread = json!({ "cwd": "/project", "sandbox": "danger-full-access" });
        hold(&held, &[server(SERVER), server("other")], &off, &mut thread);
        assert_eq!((&thread["cwd"], &thread["sandbox"]), (&json!("/project"), &Value::Null));
        assert_eq!((&thread["permissions"], &thread["environments"]), (&json!("boite_protected_one"), &json!([])));
        let config = &thread["config"];
        assert_eq!(config["permissions"]["boite_protected_one"]["filesystem"], json!({ ":root": "deny" }));
        let known = config["mcp_servers"].as_object().unwrap();
        assert_eq!(known.keys().collect::<Vec<_>>(), ["mine", SERVER]);
        assert_eq!((&known["mine"]["enabled"], &known[SERVER]["required"]), (&json!(false), &json!(true)));

        let mut launch = Launch::default();
        dress(&mut launch);
        assert_eq!(launch.args[..3], ["--strict-config", "--config", "features.shell_tool=false"]);
        assert_eq!(launch.args.len(), 1 + 2 * (OFF.len() + SET.len()));
    }
}
