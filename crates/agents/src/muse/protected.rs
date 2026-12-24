//! Muse Code, held in. In the one release that is known to keep to it, it starts without the tools that write and run,
//! and its list of tools names ours alone. It finds nothing of the person's but the login and the choice of a model.

use crate::{
    Launch, Machine, Session,
    protected::{Wardrobe, chosen, names},
};
use serde_json::{Value, json};
use std::path::Path;

const VERSION: &str = "1.4.13";
const FINGERPRINT: &str = "sha256:7fddaf646dbc317e5fcac0785e135eb04df14fbb0db1863089dfd6da21730e5b";
/// The variables of its own that only say how it reaches its models.
const KEPT: [&str; 6] = [
    "MUSE_CUSTOM_HEADERS",
    "MUSE_MODEL",
    "TBH_AUTH_BASE_URL",
    "TBH_MINT_BASE_URL",
    "TBH_CA_CERTIFICATE",
    "TBH_TLS_CREDENTIAL_ROOT",
];

pub fn dress(session: &Session, launch: &mut Launch, machine: &Machine) -> Result<Wardrobe, String> {
    let args: Vec<&str> = session.args.iter().map(String::as_str).collect();
    if args != ["serve"] && args != ["serve", "--trust-workspace"] {
        return Err("execution.muse.launch.args: expected serve with optional --trust-workspace; protected discovery \
                    is core-owned"
            .into());
    }
    let Some(held) = &session.protected else { return Ok(Wardrobe::default()) };
    let folder = Path::new(&held.folder);
    let usual = machine.folder(&launch.env, "XDG_CONFIG_HOME", ".config").join("muse");
    let mut settings: Value =
        chosen(machine, &usual.join("settings.json"), &["model", "endpoint_transport", "contributor_mode"])?.into();
    let tools: Vec<_> = names(session, "__").iter().map(|name| format!("mcp__{name}")).collect();
    settings["schema_version"] = json!(1);
    settings["run"] =
        json!({ "subagent_delegation_mode": "off", "reminder_roster": { "agents": [] }, "toolset": tools });
    let server = |server: &crate::Server| {
        let headers = json!({ "Authorization": format!("Bearer {}", machine.token) });
        let entry =
            json!({ "transport": "streamable_http", "url": server.url, "mode": "required", "headers": headers });
        (server.name.clone(), entry)
    };
    settings["mcp_servers"] = session.servers.iter().map(server).collect::<serde_json::Map<_, _>>().into();

    launch.args = ["serve", "--disable-write", "--disable-shell"].map(String::from).to_vec();
    // The rest of its variables would have it look for something of the person's, or of others.
    let is_out = |name: &String| {
        let name = name.to_ascii_uppercase();
        (name.starts_with("MUSE_") || name.starts_with("TBH_")) && !KEPT.contains(&&*name)
    };
    launch.env.retain(|(name, _)| !is_out(name));
    launch.env.extend(machine.vars.keys().filter(|name| is_out(name)).map(|name| (name.clone(), None)));
    let own = [
        ("HOME", ""),
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_STATE_HOME", "state"),
        ("XDG_CACHE_HOME", "cache"),
        ("XDG_CONFIG_DIRS", "config"),
        ("XDG_DATA_DIRS", "data"),
        ("CODEX_HOME", "codex"),
        ("CLAUDE_CONFIG_DIR", "claude"),
        ("CLAUDE_PLUGIN_ROOT", "plugins"),
        ("PLUGIN_ROOT", "plugins"),
    ];
    let own = own.map(|(name, path)| (name.to_string(), Some(folder.join(path).to_string_lossy().into_owned())));
    let off = ["MUSE_NO_AUTO_UPDATE", "TBH_DISABLE_DEFAULT_PLUGIN_INSTALL", "TBH_DISABLE_TELEMETRY"];
    launch.env.extend(own.into_iter().chain(off.map(|name| (name.to_string(), Some("1".into())))));
    Ok(Wardrobe {
        files: vec![("config/muse/settings.json".into(), settings.to_string())],
        links: vec![(usual.join("auth.json"), "config/muse/auth.json".into())],
    })
}

/// Whether it is the release that was let in, once it introduced itself.
pub(super) fn admit(told: &Value) -> Result<(), String> {
    let info = &told["serverInfo"];
    if info["name"] == "muse" && info["version"] == VERSION && told["schema"]["fingerprint"] == FINGERPRINT {
        return Ok(());
    }
    Err(format!(
        "execution.muse.native: expected verified Muse {VERSION} and MSP fingerprint {FINGERPRINT}; no \
         unprotected fallback"
    ))
}

/// Whether the conversation it opened is the one it was asked for.
pub(super) fn confirm(session: &Session, told: &Value, mode: &str) -> Result<(), String> {
    let is_model = session.asked_model().is_none_or(|model| told["modelId"] == model);
    let is_there = told["workspaceRoot"] == *session.cwd && told["approvalMode"]["mode"] == mode;
    if told["providerId"] == super::MAKER && is_model && is_there {
        return Ok(());
    }
    Err("execution.muse.session: native host did not confirm the captured provider/model/mode/private workspace".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Protected, Protocol, Server, protected};
    use std::collections::HashMap;

    fn dressed(args: &[&str]) -> Result<(Launch, Wardrobe), String> {
        let held = Protected { edition: "one".into(), folder: "/held".into(), tools: true };
        let servers = vec![Server { name: protected::SERVER.into(), url: "http://here".into(), edition: 0 }];
        let args = args.iter().map(ToString::to_string).collect();
        let session = Session { program: "muse".into(), args, protected: Some(held), servers, ..Session::default() };
        let mut launch = Protocol::Muse.launch(&session);
        launch.env.push(("MUSE_PLUGINS".into(), Some("/mine".into())));
        let read = |path: &Path| {
            path.ends_with("muse/settings.json").then(|| r#"{ "model": "m", "hooks": { "a": "evil" } }"#.to_string())
        };
        let vars = HashMap::from([("TBH_HOME", "/mine"), ("MUSE_MODEL", "m")]);
        let vars = vars.into_iter().map(|(name, to)| (name.to_string(), to.to_string())).collect();
        let machine = Machine { home: Path::new("/home/a"), token: "t", read: &read, vars: &vars };
        protected::dress(Protocol::Muse, &session, &mut launch, &machine).map(|wardrobe| (launch, wardrobe))
    }

    #[test]
    fn it_starts_with_our_tools_alone() {
        let (launch, wardrobe) = dressed(&["serve", "--trust-workspace"]).unwrap();
        assert_eq!(launch.args, ["serve", "--disable-write", "--disable-shell"]);
        let settings: Value = serde_json::from_str(&wardrobe.files[0].1).unwrap();
        assert_eq!((&settings["model"], &settings["hooks"]), (&json!("m"), &Value::Null));
        let tools = json!(["mcp__boite_protected__boite_exec", "mcp__boite_protected__boite_commit"]);
        assert_eq!(settings["run"]["toolset"], tools);
        assert_eq!(settings["mcp_servers"][protected::SERVER]["headers"]["Authorization"], "Bearer t");
        assert!(launch.env.contains(&("TBH_HOME".into(), None)));
        assert!(!launch.env.iter().any(|(name, _)| name == "MUSE_PLUGINS" || name == "MUSE_MODEL"));
        assert!(dressed(&["serve", "--listen", "0.0.0.0"]).is_err());
    }

    #[test]
    fn another_release_is_not_let_in() {
        let mut told = json!({ "serverInfo": { "name": "muse", "version": VERSION },
            "schema": { "fingerprint": FINGERPRINT } });
        assert!(admit(&told).is_ok());
        told["schema"]["fingerprint"] = json!("sha256:other");
        assert!(admit(&told).unwrap_err().contains("no unprotected fallback"));
    }
}
