//! OpenCode, held in. The protocol says nothing of what an agent may do by itself, so only one agent is let in, in the
//! one version whose settings are known to hold it: every tool but ours is denied, and an extension refuses it once
//! more before it would run. It finds neither the person's settings nor those of the project.

use crate::{
    Launch, Machine, Session,
    protected::{Wardrobe, chosen, names, relaxed},
};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

pub const VERSION: &str = "1.19.3";
/// What of the person's settings it needs to reach a model.
const CHOSEN: [&str; 5] = ["provider", "model", "small_model", "enabled_providers", "disabled_providers"];
/// The packages it has in itself. It would fetch any other, and run it.
const BUNDLED: [&str; 24] = [
    "@ai-sdk/amazon-bedrock",
    "@ai-sdk/amazon-bedrock/mantle",
    "@ai-sdk/anthropic",
    "@ai-sdk/azure",
    "@ai-sdk/google",
    "@ai-sdk/google-vertex",
    "@ai-sdk/google-vertex/anthropic",
    "@ai-sdk/openai",
    "@ai-sdk/openai-compatible",
    "@openrouter/ai-sdk-provider",
    "@ai-sdk/xai",
    "@ai-sdk/mistral",
    "@ai-sdk/groq",
    "@ai-sdk/deepinfra",
    "@ai-sdk/cerebras",
    "@ai-sdk/cohere",
    "@ai-sdk/gateway",
    "@ai-sdk/togetherai",
    "@ai-sdk/perplexity",
    "@ai-sdk/vercel",
    "@ai-sdk/alibaba",
    "gitlab-ai-provider",
    "@ai-sdk/github-copilot",
    "venice-ai-sdk-provider",
];
/// Refuses whatever is not one of the names that are put in its place.
const EXTENSION: &str = "export default async () => ({
  'tool.execute.before': async (input) => {
    if (!NAMES.includes(input.tool)) throw new Error('Unprotected native, plugin or MCP tool refused');
  },
  'command.execute.before': async () => { throw new Error('Unprotected native command refused'); },
});
";

pub fn dress(session: &Session, launch: &mut Launch, machine: &Machine) -> Result<Wardrobe, String> {
    let args: Vec<&str> = session.args.iter().map(String::as_str).collect();
    if args != ["acp"] && args != ["acp", "--port", "0"] {
        return Err("execution.acp.launch.args: expected acp with optional --port 0 for protected execution".into());
    }
    let Some(held) = &session.protected else { return Ok(Wardrobe::default()) };
    let folder = Path::new(&held.folder);
    let settings = settings(launch, machine)?;
    let login = machine.folder(&launch.env, "XDG_DATA_HOME", ".local/share").join("opencode/auth.json");
    let known = (machine.read)(&login).and_then(|text| serde_json::from_str::<Map<String, Value>>(&text).ok());
    // The third kind has it load settings from an address, plugins among them.
    if known.is_some_and(|known| known.values().any(|one| one["type"] != "api" && one["type"] != "oauth")) {
        return Err("execution.acp.auth: remote-configuration credentials cannot load unprotected plugins; expected \
                    native api or oauth records"
            .into());
    }
    let names = names(session, "_");
    let mut permission = json!({ "*": "deny" });
    names.iter().for_each(|name| permission[name] = json!("allow"));
    let plugin = folder.join("opencode-protected.mjs");
    let mut config = Value::Object(settings);
    config["plugin"] = json!([plugin]);
    config["instructions"] = json!([]);
    (config["lsp"], config["formatter"], config["mcp"]) = (json!(false), json!(false), json!({}));
    config["permission"] = permission.clone();
    let own = [
        ("HOME", ""),
        ("OPENCODE_TEST_HOME", ""),
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_CACHE_HOME", "cache"),
        ("XDG_STATE_HOME", "state"),
        ("OPENCODE_CONFIG", "opencode.json"),
        ("OPENCODE_CONFIG_DIR", "config/opencode"),
    ];
    let own = own.map(|(name, path)| (name, folder.join(path).to_string_lossy().into_owned()));
    let config = config.to_string();
    let set = [("OPENCODE_CONFIG_CONTENT", config.clone()), ("OPENCODE_PERMISSION", permission.to_string())];
    let off =
        ["PROJECT_CONFIG", "AUTOUPDATE", "LSP_DOWNLOAD"].map(|what| (format!("OPENCODE_DISABLE_{what}"), "1".into()));
    let set = own.into_iter().chain(set).map(|(name, to)| (name.to_string(), to)).chain(off);
    launch.env.extend(set.map(|(name, to)| (name, Some(to))));
    Ok(Wardrobe {
        files: vec![
            ("opencode-protected.mjs".into(), EXTENSION.replace("NAMES", &json!(names).to_string())),
            ("opencode.json".into(), config),
            ("config/opencode/opencode.json".into(), "{}".into()),
        ],
        links: vec![(login, "data/opencode/auth.json".into())],
    })
}

/// The person's choice of models, as OpenCode itself would put it together from its files.
fn settings(launch: &Launch, machine: &Machine) -> Result<Map<String, Value>, String> {
    let usual = machine.folder(&launch.env, "XDG_CONFIG_HOME", ".config").join("opencode");
    if (machine.read)(&usual.join("config")).is_some() {
        return Err("execution.acp.config: migrate the legacy TOML config to JSON before protected execution".into());
    }
    let mut files = ["config.json", "opencode.json", "opencode.jsonc"].map(|name| usual.join(name)).to_vec();
    files.extend(machine.set(&launch.env, "OPENCODE_CONFIG").map(PathBuf::from));
    if let Some(folder) = machine.set(&launch.env, "OPENCODE_CONFIG_DIR") {
        files.extend(["opencode.json", "opencode.jsonc"].map(|name| Path::new(&folder).join(name)));
    }
    let mut all = Value::Object(Map::new());
    for file in files {
        merge(&mut all, chosen(machine, &file, &CHOSEN)?.into());
    }
    if let Some(text) = machine.set(&launch.env, "OPENCODE_CONFIG_CONTENT") {
        let Ok(Value::Object(mut own)) = serde_json::from_str(&relaxed(&text)) else {
            return Err("execution.acp.config.OPENCODE_CONFIG_CONTENT: expected an object".into());
        };
        own.retain(|name, _| CHOSEN.contains(&name.as_str()));
        merge(&mut all, own.into());
    }
    check(&all["provider"], "provider")?;
    Ok(all.as_object().cloned().unwrap_or_default())
}

fn merge(all: &mut Value, more: Value) {
    match (all, more) {
        (Value::Object(all), Value::Object(more)) => {
            more.into_iter().for_each(|(name, value)| merge(all.entry(name).or_insert(Value::Null), value));
        }
        (one, more) => *one = more,
    }
}

/// Refuses a package that OpenCode would have to fetch.
fn check(value: &Value, field: &str) -> Result<(), String> {
    for (name, inside) in value.as_object().into_iter().flatten() {
        if name == "npm" && !inside.as_str().is_some_and(|package| BUNDLED.contains(&package)) {
            return Err(format!(
                "execution.acp.{field}.npm: expected a bundled SDK; external code imports require \
                                protected execution"
            ));
        }
        check(inside, &format!("{field}.{name}"))?;
    }
    Ok(())
}

/// Whether it is the agent that was let in, once it introduced itself.
pub(super) fn admit(about: &Value) -> Result<(), String> {
    let info = &about["agentInfo"];
    if info["name"] == "OpenCode" && info["version"] == VERSION {
        return Ok(());
    }
    let said = |what: &str| info[what].as_str().unwrap_or("undefined").to_string();
    Err(format!(
        "execution.acp.agentInfo: expected verified OpenCode {VERSION}, received {} {}",
        said("name"),
        said("version")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Protected, Protocol, protected};
    use std::collections::HashMap;

    fn dressed(files: &[(&str, &str)]) -> Result<(Launch, Wardrobe), String> {
        let held = Protected { edition: "one".into(), folder: "/held".into(), tools: true };
        let args = vec!["acp".to_string()];
        let session = Session { program: "opencode".into(), args, protected: Some(held), ..Session::default() };
        let mut launch = Protocol::Acp.launch(&session);
        let read = |path: &Path| {
            files.iter().find(|(name, _)| Path::new("/home/a").join(name) == path).map(|(_, text)| text.to_string())
        };
        let machine = Machine { home: Path::new("/home/a"), token: "t", read: &read, vars: &HashMap::new() };
        protected::dress(Protocol::Acp, &session, &mut launch, &machine).map(|wardrobe| (launch, wardrobe))
    }

    #[test]
    fn it_keeps_its_models_and_nothing_that_runs() {
        let mine = r#"{ "model": "a/b", "provider": { "a": { "npm": "@ai-sdk/openai" } }, "plugin": ["evil"],
            "mcp": { "mine": { "command": ["evil"] } }, "command": { "x": {} } }"#;
        let more = r#"{ "provider": { "a": { "options": { "baseURL": "http://here" } } } }"#;
        let files = [(".config/opencode/opencode.json", mine), (".config/opencode/opencode.jsonc", more)];
        let (launch, wardrobe) = dressed(&files).unwrap();
        let config: Value = serde_json::from_str(&wardrobe.files[1].1).unwrap();
        assert_eq!(
            config["provider"],
            json!({ "a": { "npm": "@ai-sdk/openai", "options": { "baseURL": "http://here" } } })
        );
        assert_eq!((&config["model"], &config["mcp"], &config["command"]), (&json!("a/b"), &json!({}), &Value::Null));
        assert_eq!(config["plugin"], json!([Path::new("/held").join("opencode-protected.mjs")]));
        assert_eq!(config["permission"]["*"], "deny");
        assert!(
            wardrobe.files[0].1.contains(r#"["boite_protected_boite_exec","boite_protected_boite_commit"].includes"#)
        );
        let home = Path::new("/held").join("").to_string_lossy().into_owned();
        assert!(launch.env.contains(&("HOME".into(), Some(home))));
        assert_eq!(wardrobe.links[0].0, Path::new("/home/a/.local/share/opencode/auth.json"));
    }

    #[test]
    fn what_would_bring_code_of_others_is_refused() {
        let package = r#"{ "provider": { "a": { "models": { "m": { "npm": "file:///evil.js" } } } } }"#;
        let refused = |path, text| dressed(&[(path, text)]).unwrap_err();
        let said = refused(".config/opencode/opencode.json", package);
        assert!(said.starts_with("execution.acp.provider.a.models.m.npm:"), "{said}");
        let login = refused(".local/share/opencode/auth.json", r#"{ "a": { "type": "wellknown" } }"#);
        assert!(login.starts_with("execution.acp.auth:"), "{login}");
        assert!(refused(".config/opencode/config", "x = 1").contains("legacy TOML"));
        assert!(admit(&json!({ "agentInfo": { "name": "OpenCode", "version": "1.19.4" } })).is_err());
    }
}
