//! An agent that works for somebody else. Everything it could do by itself is taken from it, and so is all that the
//! person set up for their own work. What is left is a server of Boite with [two tools](tools), and whatever those run
//! is held in by the system, not by the agent.
//!
//! Each agent is held in its own words, in a file `protected.rs` beside its codec. This is the one place that calls
//! them.

use crate::{Env, Launch, Protocol, Session, acp, claude, codex, muse, pi};
use api::threads::PermissionMode;
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

/// The name of the server, and those of its tools.
pub const SERVER: &str = "boite_protected";
pub const RUN: &str = "boite_exec";
pub const COMMIT: &str = "boite_commit";

/// What makes a program run code of others as it starts.
const PRELOADS: [&str; 7] = [
    "NODE_OPTIONS",
    "BUN_OPTIONS",
    "BUN_PRELOAD",
    "NODE_PATH",
    "LD_PRELOAD",
    "LD_LIBRARY_PATH",
    "DYLD_INSERT_LIBRARIES",
];

/// What an agent is told of its machine while it is dressed. Nothing here reads a file by itself.
pub struct Machine<'a> {
    /// The person's folder.
    pub home: &'a Path,
    /// The token of the agent, for those that read it from a file.
    pub token: &'a str,
    /// The text of a file, if it is there.
    pub read: &'a dyn Fn(&Path) -> Option<String>,
    /// The variables of the core, which its agents have too.
    pub vars: &'a HashMap<String, String>,
}

impl Machine<'_> {
    /// A folder that a variable names, or its usual place in the person's own.
    pub(crate) fn folder(&self, env: &Env, name: &str, usual: &str) -> PathBuf {
        self.set(env, name).map_or_else(|| self.home.join(usual), PathBuf::from)
    }

    pub(crate) fn set(&self, env: &Env, name: &str) -> Option<String> {
        let own = env.iter().rev().find(|(known, _)| known == name).map(|(_, value)| value.clone());
        own.unwrap_or_else(|| self.vars.get(name).cloned()).filter(|value| !value.is_empty())
    }
}

/// What an agent finds in the [folder](crate::Protected::folder) it has instead of the person's.
#[derive(Debug, Default, PartialEq)]
pub struct Wardrobe {
    /// Files, by their paths in it. Only their owner may read them.
    pub files: Vec<(String, String)>,
    /// Files of the person's that it still uses: those of its login.
    pub links: Vec<(PathBuf, String)>,
}

/// The names under which an agent finds the tools, `join`ed to that of the server.
pub(crate) fn names(session: &Session, join: &str) -> Vec<String> {
    let has_tools = session.protected.as_ref().is_some_and(|held| held.tools);
    let names = [RUN, COMMIT].into_iter().filter(|_| has_tools);
    names.map(|tool| format!("{SERVER}{join}{tool}")).collect()
}

/// The two tools, as MCP describes them.
pub fn tools() -> Value {
    let text = json!({ "type": "string", "minLength": 1 });
    // They reach nothing outside the room, and what they do is asked of the person by Boite itself.
    let hints = json!({ "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false });
    json!([
        {
            "name": RUN,
            "description": "Execute an argv vector in the protected project filesystem. Use this for project reads, \
                edits, builds and tests. The environment is offline, contains no host credentials and cannot access \
                other host files. No sandbox escape or elevation is available.",
            "inputSchema": { "type": "object", "additionalProperties": false, "properties": {
                "command": text, "args": { "type": "array", "items": { "type": "string" } },
                "cwd": { "type": "string" },
            }, "required": ["command", "args"] },
            "annotations": hints,
        },
        {
            "name": COMMIT,
            "description": "Commit only validated project edits on this shared job's captured host branch. Git \
                metadata and host hooks remain inaccessible to tools.",
            "inputSchema": { "type": "object", "additionalProperties": false, "properties": {
                "message": { "type": "string", "minLength": 1, "maxLength": 500 },
            }, "required": ["message"] },
            "annotations": hints,
        },
    ])
}

/// Why an agent cannot be held in, for those that cannot. It says so before it is given any work.
pub fn refusal(protocol: Protocol, provider: &str, has_walls: bool) -> Option<&'static str> {
    match protocol {
        Protocol::Echo => None,
        Protocol::Acp if provider != "opencode" || !has_walls => Some(
            "Protected ACP requires verified OpenCode 1.19.3 with its core-owned extension and a native host \
             boundary; generic ACP claims are insufficient",
        ),
        Protocol::Dsh => Some("DeepSeek Harness has no verified protected host boundary for its tools yet"),
        _ if has_walls => None,
        Protocol::Pi => Some(
            "pi protected tools require its native extension and a supported native host boundary; native approvals \
             remain unavailable",
        ),
        Protocol::Claude => {
            Some("Claude protected tools require a supported native host boundary and its userspace helper")
        }
        Protocol::Codex => {
            Some("Codex protected tools require a supported native host boundary and its userspace helper")
        }
        Protocol::Acp | Protocol::Muse => Some(
            "Muse protected execution requires verified native 1.4.13 with mandatory MCP-only admission and a \
             supported native host boundary",
        ),
    }
}

/// Whether an agent keeps to a mode of permissions while it is held in, and does not take a wider one instead.
pub fn keeps(protocol: Protocol, provider: &str, mode: PermissionMode) -> bool {
    match protocol {
        Protocol::Acp => provider == "opencode" && matches!(mode, PermissionMode::Default | PermissionMode::Plan),
        Protocol::Echo => mode == PermissionMode::Default,
        Protocol::Pi => matches!(mode, PermissionMode::Yolo | PermissionMode::BypassPermissions),
        Protocol::Dsh => false,
        Protocol::Claude | Protocol::Codex | Protocol::Muse => true,
    }
}

/// Nothing outside of its project is shown for it, and it works in the mode and with the effort it was given or not at
/// all. Where an agent that reads what it finds around it works: beside the project, in a folder with nothing in it. pi
/// is told where it keeps its conversation.
pub fn settle(protocol: Protocol, session: &mut Session) {
    (session.attaches, session.strict) = (false, true);
    let Some(held) = &session.protected else { return };
    let inside = |name: &str| Path::new(&held.folder).join(name).to_string_lossy().into_owned();
    let (workspace, sessions) = (inside("workspace"), inside("sessions"));
    if matches!(protocol, Protocol::Acp | Protocol::Muse | Protocol::Pi) {
        session.cwd = workspace;
    }
    if protocol == Protocol::Pi {
        session.kept = Some(sessions);
    }
}

/// Changes what an agent is started with, and says what its folder must hold by then.
pub fn dress(
    protocol: Protocol,
    session: &Session,
    launch: &mut Launch,
    machine: &Machine,
) -> Result<Wardrobe, String> {
    launch.env.extend(PRELOADS.map(|name| (name.into(), None)));
    match protocol {
        Protocol::Claude => claude::protected::dress(session, launch),
        Protocol::Codex => codex::protected::dress(launch),
        Protocol::Acp => return acp::protected::dress(session, launch, machine),
        Protocol::Muse => return muse::protected::dress(session, launch, machine),
        Protocol::Pi => return pi::protected::dress(session, launch, machine),
        Protocol::Echo | Protocol::Dsh => {}
    }
    Ok(Wardrobe::default())
}

/// What a file of settings says under these names, and nothing else of it: not one of them may name a program.
pub(crate) fn chosen(machine: &Machine, file: &Path, names: &[&str]) -> Result<Map<String, Value>, String> {
    let Some(text) = (machine.read)(file) else { return Ok(Map::new()) };
    let whole = serde_json::from_str::<Value>(&relaxed(&text)).unwrap_or_default();
    let Value::Object(mut whole) = whole else {
        return Err(format!("execution.config.{}: expected an object", file.display()));
    };
    whole.retain(|name, _| names.contains(&name.as_str()));
    Ok(whole)
}

/// A JSON file that a person wrote, without its comments and the commas that are too many.
pub(crate) fn relaxed(text: &str) -> String {
    let (mut plain, mut signs, mut is_text) = (String::with_capacity(text.len()), text.chars().peekable(), false);
    while let Some(sign) = signs.next() {
        match (sign, signs.peek()) {
            ('\\', Some(_)) if is_text => plain.extend([sign, signs.next().unwrap_or_default()]),
            ('"', _) => {
                is_text = !is_text;
                plain.push(sign);
            }
            ('/', Some('/')) if !is_text => while signs.next_if(|sign| *sign != '\n').is_some() {},
            ('/', Some('*')) if !is_text => {
                let mut last = ' ';
                signs.next();
                for sign in signs.by_ref() {
                    if (last, sign) == ('*', '/') {
                        break;
                    }
                    last = sign;
                }
            }
            (']' | '}', _) if !is_text => {
                let end = plain.trim_end();
                if let Some(end) = end.strip_suffix(',') {
                    plain.truncate(end.len());
                }
                plain.push(sign);
            }
            _ => plain.push(sign),
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_a_person_wrote_is_read() {
        let text = "{ // the model\n \"model\": \"a//b\", /* no\n more */ \"list\": [1, 2, ], \"quote\": \"\\\"}\", }";
        let value: Value = serde_json::from_str(&relaxed(text)).unwrap();
        assert_eq!(value, json!({ "model": "a//b", "list": [1, 2], "quote": "\"}" }));
    }
}
