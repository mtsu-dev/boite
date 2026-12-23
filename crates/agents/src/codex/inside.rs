//! The agents Codex runs inside itself, as the card of the call that started or asked one.

use super::items::status;
use crate::read::text;
use api::messages::{NativeStatus, NativeUpdate, Tool, ToolStatus};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// How much of a task and of an answer is kept, in characters.
const MOST: usize = 4000;

pub fn card(item: &Value, is_over: bool) -> Tool {
    let tool = Tool { tool_id: text(&item["id"]), name: "Agent".into(), ..Tool::default() };
    if item["type"] == "subAgentActivity" {
        let status = match item["kind"].as_str() {
            Some("completed") => NativeStatus::Done,
            Some("interrupted") => NativeStatus::Stopped,
            Some("started") => NativeStatus::Running,
            _ => NativeStatus::Unknown,
        };
        let name = item["agentPath"].as_str().map(String::from);
        let one = item["agentThreadId"].as_str().map(|id| NativeUpdate { name, ..told(id, status) });
        return Tool {
            input: json!({ "action": item["kind"], "agent": item["agentPath"] }),
            status: ToolStatus::Done,
            native_agents: Some(one.into_iter().collect()),
            ..tool
        };
    }
    let states = &item["agentsStates"];
    let named = item["receiverThreadIds"].as_array().into_iter().flatten().filter_map(Value::as_str);
    let mut seen = BTreeSet::new();
    let ids = named.chain(states.as_object().into_iter().flatten().map(|(id, _)| id.as_str()));
    let ids: Vec<_> = ids.filter(|id| seen.insert(*id)).collect();
    let start = |value: &Value| value.as_str().map(|text| text.chars().take(MOST).collect::<String>());
    let agents = ids.iter().map(|id| {
        let state = &states[*id];
        let status = match state["status"].as_str() {
            Some("completed") => NativeStatus::Done,
            Some("errored") => NativeStatus::Error,
            Some("shutdown" | "interrupted") => NativeStatus::Stopped,
            Some("running" | "pendingInit") => NativeStatus::Running,
            _ => NativeStatus::Unknown,
        };
        NativeUpdate {
            task: start(&item["prompt"]).filter(|_| item["tool"] == "spawnAgent"),
            model: item["model"].as_str().map(String::from),
            result: start(&state["message"]).filter(|said| !said.is_empty()),
            ..told(id, status)
        }
    });
    Tool {
        input: json!({ "action": item["tool"], "agents": ids, "prompt": item["prompt"], "model": item["model"] }),
        output: Some(if states.is_object() { states.to_string() } else { "{}".into() }),
        status: status(item, is_over),
        native_agents: Some(agents.collect()),
        ..tool
    }
}

fn told(id: &str, status: NativeStatus) -> NativeUpdate {
    NativeUpdate { id: id.into(), name: None, task: None, model: None, status, result: None }
}

/// Keeps those that still work, by what each is for.
pub fn keep(working: &mut BTreeMap<String, String>, item: &Value) {
    if !matches!(item["type"].as_str(), Some("collabAgentToolCall" | "subAgentActivity")) {
        return;
    }
    for NativeUpdate { id, name, task, status, .. } in card(item, true).native_agents.into_iter().flatten() {
        match status {
            NativeStatus::Running => {
                let task = task.or(working.remove(&id)).or(name).unwrap_or_else(|| id.clone());
                working.insert(id, task);
            }
            // The call only names it.
            NativeStatus::Unknown if item["agentsStates"][&*id]["status"] != "notFound" => {}
            _ => drop(working.remove(&id)),
        }
    }
}
