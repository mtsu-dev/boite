//! What Antigravity does in a way of its own: its failures are its answer, its questions are permissions, and what a call
//! is given and gives back has a different name in each version.

pub mod failure;
pub mod models;
pub mod output;
pub mod payload;
#[cfg(test)]
mod tests;

use crate::{Session, read::words};
use serde_json::{Value, json};

/// Boite has subagents of its own, and the workflow tool writes a file into the project.
const OFF: [&str; 2] = ["run_workflow", "invoke_subagent"];

/// What it is told with the folder, which only the versions since 1.4.2 read.
pub fn meta(about: &Value, session: &Session) -> Result<Option<Value>, String> {
    let version = about["agentInfo"]["version"].as_str();
    let tools = session.context.as_ref().and_then(|context| context.tools.as_ref());
    if !version.is_some_and(is_recent) {
        let version = version.unwrap_or("of an unknown version");
        return match tools {
            Some(_) => Err(format!(
                "context.tools: Antigravity {version} cannot start with only some of its tools; that needs 1.4.2 or later"
            )),
            None => Ok(None),
        };
    }
    let mut told = json!({ "disabledTools": OFF });
    if let Some(tools) = tools {
        told["enabledTools"] = tools.iter().filter(|tool| !OFF.contains(&tool.as_str())).cloned().collect();
    }
    Ok(Some(json!({ "antigravity": told })))
}

fn is_recent(version: &str) -> bool {
    let number = |part: &str| part.split(|it: char| !it.is_ascii_digit()).next()?.parse::<u32>().ok();
    let numbers: Vec<_> = version.split('.').map_while(number).take(3).collect();
    numbers.len() == 3 && numbers >= vec![1, 4, 2]
}

/// Whether a permission is a question: it then has answers of its own.
pub fn is_question(call: &str, options: &Value) -> bool {
    call.starts_with("interaction_") && options.as_array().is_some_and(|options| !options.is_empty())
}

/// Whether a call starts agents that work on after it.
pub fn launches(told: &Value) -> bool {
    let kind = &told["kind"];
    let named = matches!(
        words(&told["title"]),
        "Running invoke_subagent"
            | "Run invoke_subagent?"
            | "Running start_subagent"
            | "Run start_subagent?"
            | "swarm"
            | "Running swarm"
            | "Run swarm?"
    );
    named && (kind.is_null() || kind == "other") && told["_meta"]["is_mcp_tool_call"] != true
}
