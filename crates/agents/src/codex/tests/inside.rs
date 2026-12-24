//! The agents Codex runs inside itself.

use super::*;
use crate::codex::inside::keep;
use api::messages::{NativeStatus, NativeUpdate};
use std::collections::BTreeMap;

/// What a call tells of the agents inside.
fn told(method: &str, item: Value) -> (Tool, Vec<NativeUpdate>) {
    let mut talk = Talk::running(Session::default());
    let (events, _) = talk.hear([notice(method, json!({ "threadId": "t", "turnId": "u", "item": item }))]);
    let Event::Tool(tool) = events[0].clone() else { panic!("{events:?}") };
    let agents = tool.native_agents.clone().expect("the agents it tells of");
    (*tool, agents)
}

#[test]
fn an_agent_inside_is_followed_from_its_start_to_its_answer() {
    let start = json!({ "type": "collabAgentToolCall", "id": "i", "tool": "spawnAgent", "status": "inProgress",
        "receiverThreadIds": ["one"], "prompt": "Read the docs", "model": "small", "agentsStates": {} });
    let (tool, agents) = told("item/started", start);
    assert_eq!((&*tool.name, tool.status), ("Agent", ToolStatus::Running));
    let one = NativeUpdate {
        id: "one".into(),
        name: None,
        task: Some("Read the docs".into()),
        model: Some("small".into()),
        status: NativeStatus::Unknown,
        result: None,
    };
    assert_eq!(agents, [one]);

    let wait = json!({ "type": "collabAgentToolCall", "id": "j", "tool": "wait", "status": "completed",
        "receiverThreadIds": ["one", "two"], "prompt": "not a task", "agentsStates": {
            "one": { "status": "completed", "message": "All is said" }, "two": { "status": "errored", "message": "" },
            "three": { "status": "running" }, "four": { "status": "shutdown" } } });
    let (tool, agents) = told("item/completed", wait);
    assert_eq!(tool.status, ToolStatus::Done);
    let seen: Vec<_> = agents.iter().map(|one| (&*one.id, one.status, one.result.as_deref())).collect();
    assert_eq!(seen[..2], [("one", NativeStatus::Done, Some("All is said")), ("two", NativeStatus::Error, None)]);
    let mut others = seen[2..].to_vec();
    others.sort_by_key(|(id, ..)| *id);
    assert_eq!(others, [("four", NativeStatus::Stopped, None), ("three", NativeStatus::Running, None)]);
    assert!(agents.iter().all(|one| one.task.is_none()), "only the call that starts one names its task");
}

#[test]
fn what_an_agent_inside_does_is_told_under_its_path() {
    for (kind, status) in [
        ("started", NativeStatus::Running),
        ("completed", NativeStatus::Done),
        ("interrupted", NativeStatus::Stopped),
        ("moved", NativeStatus::Unknown),
    ] {
        let item = json!({ "type": "subAgentActivity", "id": "i", "kind": kind, "agentThreadId": "one",
            "agentPath": "/root/reader" });
        let (_, agents) = told("item/completed", item);
        let [one] = &agents[..] else { panic!("{agents:?}") };
        assert_eq!((&*one.id, one.name.as_deref(), one.status), ("one", Some("/root/reader"), status));
    }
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
    let commands = BTreeMap::from([("c".into(), "npm run dev".into())]);
    let codex = Codex { agents: working, turn: Turn { commands, ..Turn::default() }, ..Codex::default() };
    assert_eq!(codex.lost(), ["npm run dev", "subagent: /x"]);
}
