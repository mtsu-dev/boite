//! pi, held in. It asks nobody before it runs a tool, so an extension of Boite refuses every one but ours, and says
//! that it is there before pi is told anything. Nothing else of the person's or of the project's is loaded.

use crate::{
    Launch, Machine, Session,
    protected::{SERVER, Wardrobe, chosen, relaxed, tools},
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// Where pi has its settings.
const HOME: &str = "PI_CODING_AGENT_DIR";
const EXTENSION: (&str, &str) = ("pi-protected.mjs", include_str!("extensions/pi-protected.mjs"));
/// What the extension has to know: where our tools are, and what they are.
const HELD: &str = "BOITE_PROTECTED";
/// What it says once it is there.
pub(super) const READY: &str = "boite:protected";
/// What of the person's settings says which model it runs, and how.
const CHOSEN: [&str; 4] = ["defaultProvider", "defaultModel", "defaultThinkingLevel", "cacheWarming"];
/// Without its own tools, and without whatever it would find by itself.
const BARE: [&str; 9] = [
    "--no-builtin-tools",
    "--no-extensions",
    "--no-mcp",
    "--no-skills",
    "--no-prompt-templates",
    "--no-context-files",
    "--no-themes",
    "--no-approve",
    "--extension",
];

pub fn dress(session: &Session, launch: &mut Launch, machine: &Machine) -> Result<Wardrobe, String> {
    if session.args != ["--mode", "rpc"] {
        return Err("execution.pi.launch.args: expected only --mode rpc for protected execution".into());
    }
    let Some(held) = &session.protected else { return Ok(Wardrobe::default()) };
    let folder = Path::new(&held.folder);
    let usual = usual(launch, machine)?;
    let settings = Value::Object(chosen(machine, &usual.join("settings.json"), &CHOSEN)?);
    let mut files =
        vec![(EXTENSION.0.into(), EXTENSION.1.into()), ("agent/settings.json".into(), settings.to_string())];
    for name in ["auth.json", "models.json"] {
        let Some(text) = (machine.read)(&usual.join(name)) else { continue };
        let whole = serde_json::from_str::<Value>(&relaxed(&text)).ok().filter(Value::is_object);
        let whole = whole.ok_or_else(|| format!("execution.pi.config.{name}: expected an object"))?;
        check(&whole, name, false)?;
        // Its list of models is a copy: one that is changed later is another agent's.
        if name == "models.json" {
            files.push(("agent/models.json".into(), whole.to_string()));
        }
    }
    let inside = |path: &str| folder.join(path).to_string_lossy().into_owned();
    let extension = inside(EXTENSION.0);
    // That of Boite that is there for any conversation stays the first.
    let after = launch.args.iter().position(|arg| arg == "--extension").map_or(launch.args.len(), |at| at + 2);
    launch.args.splice(after..after, BARE.into_iter().chain([&*extension]).map(String::from));
    let server = session.servers.iter().find(|server| server.name == SERVER).map(|server| &server.url);
    let own = json!({ "url": server, "tools": if held.tools { tools() } else { json!([]) } });
    let set = [(HOME, inside("agent")), ("PI_OFFLINE", "1".into()), (HELD, own.to_string())];
    launch.env.extend(set.map(|(name, value)| (name.into(), Some(value))));
    Ok(Wardrobe { files, links: vec![(usual.join("auth.json"), "agent/auth.json".into())] })
}

/// The person's settings of pi, as it looks for them itself. It would look for some beside each project.
fn usual(launch: &Launch, machine: &Machine) -> Result<PathBuf, String> {
    let Some(set) = machine.set(&launch.env, HOME) else { return Ok(machine.home.join(".pi/agent")) };
    let folder = match set.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => machine.home.join(rest.trim_start_matches('/')),
        _ => set.into(),
    };
    let is_whole = folder.is_absolute() || folder.has_root();
    is_whole
        .then_some(folder)
        .ok_or_else(|| format!("execution.pi.{HOME}: expected a whole path for protected execution"))
}

/// Refuses a login that a command gives: pi would run it, outside of the room.
fn check(value: &Value, field: &str, is_run: bool) -> Result<(), String> {
    if is_run && value.as_str().is_some_and(|text| text.starts_with('!')) {
        return Err(format!(
            "execution.pi.config.{field}: command-valued authentication requires a protected credential helper"
        ));
    }
    let inside = |name: &str, value: &Value| {
        check(value, &format!("{field}.{name}"), is_run || ["key", "apiKey", "headers"].contains(&name))
    };
    match value {
        Value::Object(fields) => fields.iter().try_for_each(|(name, value)| inside(name, value)),
        Value::Array(items) => items.iter().enumerate().try_for_each(|(at, value)| inside(&at.to_string(), value)),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Env, Protected, Protocol, Server, protected};
    use std::collections::HashMap;

    fn dressed(args: &[&str], own: Env, files: &[(&str, &str)]) -> Result<(Launch, Wardrobe), String> {
        let held = Protected { edition: "one".into(), folder: "/held".into(), tools: true };
        let servers = vec![Server { name: SERVER.into(), url: "http://here".into(), edition: 0 }];
        let args = args.iter().map(ToString::to_string).collect();
        let (program, additions, name) = ("pi".into(), "/own".into(), Some("n".into()));
        let mut session =
            Session { program, args, additions, name, servers, protected: Some(held), ..Session::default() };
        protected::settle(Protocol::Pi, &mut session);
        let mut launch = Protocol::Pi.launch(&session);
        launch.env.extend(own);
        let read = |path: &Path| {
            files.iter().find(|(name, _)| Path::new("/home/a/pi").join(name) == path).map(|(_, text)| text.to_string())
        };
        let vars = HashMap::from([(HOME.to_string(), "~/pi".to_string())]);
        let machine = Machine { home: Path::new("/home/a"), token: "t", read: &read, vars: &vars };
        protected::dress(Protocol::Pi, &session, &mut launch, &machine).map(|wardrobe| (launch, wardrobe))
    }

    #[test]
    fn it_starts_with_our_tools_alone() {
        let files = [
            ("auth.json", r#"{ "a": { "type": "api_key", "key": "k" } }"#),
            ("models.json", r#"{ "providers": { "a": { "apiKey": "k", "models": [{ "id": "m" }], }, } } // mine"#),
            ("settings.json", r#"{ "defaultModel": "m", "extensions": ["evil"], "defaultTools": ["bash"] }"#),
        ];
        let (launch, wardrobe) = dressed(&["--mode", "rpc"], vec![], &files).unwrap();
        let args = launch.args.join(" ").replace('\\', "/");
        let expected = "--mode rpc --session-id n --session-dir /held/sessions --extension /own/pi-effort-default.mjs \
                        --no-builtin-tools --no-extensions --no-mcp --no-skills --no-prompt-templates \
                        --no-context-files --no-themes --no-approve --extension /held/pi-protected.mjs --extension \
                        /own/pi-cache-warming.mjs";
        assert_eq!(args, expected);
        let set = |name: &str| launch.env.iter().rev().find(|(known, _)| known == name).unwrap().1.clone().unwrap();
        assert_eq!((set(HOME).replace('\\', "/"), set("PI_OFFLINE")), ("/held/agent".into(), "1".into()));
        let own: Value = serde_json::from_str(&set(HELD)).unwrap();
        assert_eq!((&own["url"], &own["tools"][0]["name"]), (&json!("http://here"), &json!("boite_exec")));

        let laid = |name: &str| {
            let text = &wardrobe.files.iter().find(|(path, _)| path == name).unwrap().1;
            serde_json::from_str::<Value>(text).unwrap()
        };
        assert_eq!(laid("agent/settings.json"), json!({ "defaultModel": "m" }));
        assert_eq!(laid("agent/models.json")["providers"]["a"]["models"][0]["id"], "m");
        assert_eq!(wardrobe.links, [(Path::new("/home/a/pi").join("auth.json"), "agent/auth.json".into())]);
        assert!(!wardrobe.files.iter().any(|(_, text)| text.contains("evil")));
    }

    #[test]
    fn what_would_run_outside_of_the_room_is_refused() {
        let rpc = ["--mode", "rpc"];
        let refused = |args: &[&str], own: Env, files: &[(&str, &str)]| dressed(args, own, files).unwrap_err();
        assert!(refused(&["--mode", "rpc", "--extension", "/x.mjs"], vec![], &[]).contains("only --mode rpc"));
        let run = [("models.json", r#"{ "providers": { "a": { "headers": { "x": ["!cat /etc/passwd"] } } } }"#)];
        let why = refused(&rpc, vec![], &run);
        assert!(why.starts_with("execution.pi.config.models.json.providers.a.headers.x.0: command-valued"), "{why}");
        assert!(refused(&rpc, vec![], &[("auth.json", r#"{ "a": { "key": "!pass a" } }"#)]).contains("command-valued"));
        assert!(refused(&rpc, vec![(HOME.into(), Some("here".into()))], &[]).contains("a whole path"));
    }
}
