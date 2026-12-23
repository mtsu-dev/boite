//! The agents that Codex starts by itself. A card tells what it did with them, and how each of them does.

use crate::read::{list, string};
use api::team::{NativeStatus, NativeUpdate};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// How much is told of what one was asked and of what it answered.
const SHOWN: usize = 4000;

/// Those that a call was for, by their names there: those it was sent to, then those it tells the state of.
pub fn named(item: &Value) -> Vec<String> {
    let states = item["agentsStates"].as_object().into_iter().flat_map(Map::keys).map(String::as_str);
    let mut ids: Vec<String> = vec![];
    for id in list(&item["receiverThreadIds"]).filter_map(Value::as_str).chain(states) {
        if !ids.iter().any(|known| known == id) {
            ids.push(id.into());
        }
    }
    ids
}

/// What an item says of them, when it is about them.
pub fn told(item: &Value) -> Option<Vec<NativeUpdate>> {
    let start = |text: &Value| string(text).map(|text| text.chars().take(SHOWN).collect::<String>());
    let nothing =
        |id| NativeUpdate { id, name: None, task: None, model: None, status: NativeStatus::Unknown, result: None };
    match item["type"].as_str()? {
        "collabAgentToolCall" => {
            let one = |id: String| {
                let state = &item["agentsStates"][&*id];
                let task = start(&item["prompt"]).filter(|_| item["tool"] == "spawnAgent");
                let status = match state["status"].as_str() {
                    Some("completed") => NativeStatus::Done,
                    Some("errored") => NativeStatus::Error,
                    Some("shutdown" | "interrupted") => NativeStatus::Stopped,
                    Some("running" | "pendingInit") => NativeStatus::Running,
                    _ => NativeStatus::Unknown,
                };
                let (model, result) = (string(&item["model"]), start(&state["message"]));
                NativeUpdate { task, model, status, result, ..nothing(id) }
            };
            Some(named(item).into_iter().map(one).collect())
        }
        "subAgentActivity" => {
            let status = match item["kind"].as_str() {
                Some("started") => NativeStatus::Running,
                Some("completed") => NativeStatus::Done,
                Some("interrupted") => NativeStatus::Stopped,
                _ => NativeStatus::Unknown,
            };
            let one = |id| NativeUpdate { name: string(&item["agentPath"]), status, ..nothing(id) };
            Some(string(&item["agentThreadId"]).map(one).into_iter().collect())
        }
        _ => None,
    }
}

/// Keeps those that still work, by what each is for.
pub fn keep(working: &mut BTreeMap<String, String>, item: &Value) {
    for NativeUpdate { id, name, task, status, .. } in told(item).into_iter().flatten() {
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

#[cfg(test)]
mod tests {
    use super::{
        super::{Codex, items::card},
        *,
    };
    use crate::Codec;
    use NativeStatus::*;
    use api::messages::ToolStatus;
    use serde_json::json;

    #[test]
    fn a_card_tells_how_each_agent_of_codex_does() {
        let spawned = json!({ "id": "spawn", "type": "collabAgentToolCall", "tool": "spawnAgent",
            "status": "completed", "receiverThreadIds": ["b", "a"], "prompt": "Review", "model": "reviewer",
            "agentsStates": { "a": { "status": "running" } } });
        let card = card(&spawned, true).unwrap();
        assert_eq!((&*card.name, &card.input["agents"]), ("Agent", &json!(["b", "a"])));
        let told: Vec<_> = card.native_agents.unwrap().into_iter().map(|it| (it.id, it.status, it.task)).collect();
        let task = Some("Review".to_string());
        assert_eq!(told, [("b".into(), Unknown, task.clone()), ("a".into(), Running, task)]);
        let waited = json!({ "id": "wait", "type": "collabAgentToolCall", "tool": "wait", "prompt": "Review",
            "agentsStates": { "a": { "status": "errored", "message": "No" }, "b": { "status": "completed" },
                "c": { "status": "interrupted" }, "d": { "status": "notFound" } } });
        let told: Vec<_> = told_of(&waited).into_iter().map(|it| (it.status, it.result, it.task)).collect();
        let expected = [(Error, Some("No".into()), None), (Done, None, None), (Stopped, None, None)];
        assert_eq!(told[..3], expected);
        assert_eq!(told[3], (Unknown, None, None));
    }

    #[test]
    fn what_an_agent_of_codex_does_is_a_card_that_is_over() {
        let item = json!({ "id": "x", "type": "subAgentActivity", "kind": "started", "agentPath": "/root/a",
            "agentThreadId": "a" });
        let one = told_of(&item).remove(0);
        assert_eq!((&*one.id, one.name.as_deref(), one.status), ("a", Some("/root/a"), Running));
        assert_eq!(card(&item, false).unwrap().status, ToolStatus::Done);
        assert_eq!(told_of(&json!({ "type": "subAgentActivity", "kind": "started" })), []);
        assert_eq!(told(&json!({ "type": "sleep" })), None);
    }

    #[test]
    fn an_agent_is_kept_while_it_works() {
        let mut working = BTreeMap::new();
        let call = |tool: &str, state: &str| {
            json!({ "type": "collabAgentToolCall", "tool": tool, "prompt": "Review", "receiverThreadIds": ["b"],
                "agentsStates": { "a": { "status": state } } })
        };
        keep(&mut working, &call("spawnAgent", "pendingInit"));
        let started = json!({ "type": "subAgentActivity", "kind": "started", "agentPath": "/x", "agentThreadId": "a" });
        keep(&mut working, &started);
        assert_eq!(working, BTreeMap::from([("a".into(), "Review".into())]));
        for state in ["completed", "errored", "notFound"] {
            keep(&mut working, &call("wait", state));
            assert_eq!(working, BTreeMap::new());
            keep(&mut working, &started);
            assert_eq!(working["a"], "/x");
        }
        let codex = Codex { agents: working, ..Codex::default() };
        assert_eq!(codex.lost(), ["subagent: /x"]);
    }

    fn told_of(item: &Value) -> Vec<NativeUpdate> {
        told(item).unwrap()
    }
}
