//! The servers of a person's own file of Claude that are programs. Claude would start every one with each conversation,
//! needed or not: here one starts when something is asked of it. The others stay with Claude, and so does one whose
//! command has a variable in it, which only Claude fills in.

use super::{door, session::Env};
use crate::App;
use agents::{Protocol, Session};
use api::{
    mcp::{Scope, Server, Values, Way},
    threads::Thread,
};
use parking_lot::Mutex;
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use ring::digest::{SHA256, digest};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    env, fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

/// How the entries of these begin.
const PART: &str = "own/";
const FILE: &str = ".claude.json";
/// The person who says `0` here has Claude start them.
const SWITCH: &str = "BOITE_LAZY_MCP";
const FOLDER: &str = "CLAUDE_CONFIG_DIR";

/// The files as they were read. They hold all that Claude remembers, and can weigh megabytes.
#[derive(Default)]
pub struct Files(Mutex<HashMap<PathBuf, Read>>);

/// When a file was written and how long it is, and its servers and what the projects turned off.
type Read = (Option<SystemTime>, u64, Arc<Found>);

#[derive(Default)]
struct Found {
    servers: Vec<Server>,
    /// By the folder of a project.
    off: BTreeMap<String, Vec<String>>,
}

pub fn is_own(server: &str) -> bool {
    server.starts_with(PART)
}

/// The entries for an agent that is about to start with these variables.
pub fn entries(app: &App, protocol: Protocol, session: &Session, env: &Env) -> Vec<agents::Server> {
    if protocol != Protocol::Claude || session.context.as_ref().is_some_and(|context| !context.mcp) {
        return vec![];
    }
    let entry = |server: Server| {
        let name = utf8_percent_encode(&server.name, NON_ALPHANUMERIC);
        // It is the same entry whatever its command is, so that an agent at work goes on.
        let url = format!("{}{}/{PART}{name}", app.url, door::ROUTE);
        agents::Server { url, name: server.name, edition: 0 }
    };
    servers(app, home(env).or_else(|| session.home.clone()), &session.cwd).into_iter().map(entry).collect()
}

/// The server of an entry.
pub fn of(app: &App, thread: &Thread, entry: &str) -> Option<Server> {
    let name = percent_decode_str(entry.strip_prefix(PART)?).decode_utf8().ok()?;
    let env = app.mcp.sessions.env(thread.id)?;
    servers(app, home(&env), &thread.cwd).into_iter().find(|server| server.name == name)
}

fn home(env: &Env) -> Option<String> {
    env.iter().rev().find(|(name, _)| name == FOLDER)?.1.clone()
}

fn servers(app: &App, home: Option<String>, folder: &str) -> Vec<Server> {
    if env::var_os(SWITCH).is_some_and(|value| value == "0") {
        return vec![];
    }
    let folder_of = home.map(PathBuf::from).or_else(|| env::var_os(FOLDER).map(PathBuf::from));
    let folder_of = folder_of.filter(|folder| folder != Path::new("")).or_else(env::home_dir);
    let Some(folder_of) = folder_of else { return vec![] };
    let found = app.mcp.files.read(folder_of.join(FILE));
    let off = [folder.to_string(), folder.replace('\\', "/")].iter().find_map(|folder| found.off.get(folder));
    let is_on = |server: &&Server| off.is_none_or(|off| !off.contains(&server.name));
    found.servers.iter().filter(is_on).cloned().collect()
}

impl Files {
    fn read(&self, file: PathBuf) -> Arc<Found> {
        let Ok(now) = fs::metadata(&file) else { return Arc::default() };
        let (written, length) = (now.modified().ok(), now.len());
        let mut all = self.0.lock();
        if let Some((_, _, found)) = all.get(&file).filter(|(when, long, _)| (*when, *long) == (written, length)) {
            return found.clone();
        }
        let found = Arc::new(read(&file).unwrap_or_default());
        all.insert(file, (written, length, found.clone()));
        found
    }
}

fn read(file: &Path) -> Option<Found> {
    let config = serde_json::from_slice::<Value>(&fs::read(file).ok()?).ok()?;
    let servers = config["mcpServers"].as_object().into_iter().flatten();
    let projects = config["projects"].as_object().into_iter().flatten();
    Some(Found {
        servers: servers.filter_map(|(name, entry)| server(name, entry)).collect(),
        off: projects.map(|(folder, project)| (folder.clone(), texts(&project["disabledMcpServers"]))).collect(),
    })
}

fn texts(list: &Value) -> Vec<String> {
    list.as_array().into_iter().flatten().filter_map(|text| Some(text.as_str()?.into())).collect()
}

/// A program as a server like the others. The same command is the same server, whoever has it.
fn server(name: &str, entry: &Value) -> Option<Server> {
    let command = entry["command"].as_str().filter(|command| !command.is_empty())?.to_string();
    if entry.get("type").is_some_and(|kind| kind != "stdio") {
        return None;
    }
    let args = texts(&entry["args"]);
    let args = if entry["args"].as_array().is_some_and(|all| all.len() == args.len()) { args } else { vec![] };
    let env = entry["env"].as_object().into_iter().flatten();
    let env = env.filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_string()))).collect::<Values>();
    if [&command].into_iter().chain(&args).chain(env.values()).any(|text| text.contains("${")) {
        return None;
    }
    let hash = digest(&SHA256, serde_json::to_string(&(&command, &args, &env)).ok()?.as_bytes());
    let hash = hash.as_ref()[..16].iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    Some(Server {
        id: format!("{PART}{hash}"),
        name: name.into(),
        way: Way::Stdio { command, args },
        enabled: true,
        scope: Scope::Global,
        project_ids: vec![],
        env,
        headers: Values::new(),
        env_keys: vec![],
        header_keys: vec![],
        secret_env_keys: vec![],
        secret_header_keys: vec![],
        agents: BTreeMap::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_programs_are_taken_over() {
        let cases = [
            (json!({ "command": "one", "args": ["-a"], "env": { "A": "1", "B": 2 } }), true),
            (json!({ "type": "stdio", "command": "one" }), true),
            (json!({ "type": "http", "url": "https://a.test/mcp" }), false),
            (json!({ "type": "sse", "command": "one" }), false),
            (json!({ "command": "" }), false),
            (json!({ "command": "one", "args": ["${HOME}/x"] }), false),
            (json!({ "command": "one", "env": { "A": "${KEY}" } }), false),
        ];
        for (entry, expected) in cases {
            assert_eq!(server("one", &entry).is_some(), expected, "{entry}");
        }
        let id = |entry: Value| server("one", &entry).unwrap().id;
        assert_eq!(id(json!({ "command": "one" })), id(json!({ "command": "one", "args": [] })));
        assert_ne!(id(json!({ "command": "one" })), id(json!({ "command": "one", "args": ["-a"] })));
    }
}
