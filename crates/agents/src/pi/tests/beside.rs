//! What pi and its extensions leave running.

use super::*;
use api::threads::BackgroundState;

#[test]
fn an_agent_beside_the_conversation_begins_a_turn_when_it_is_done() {
    let mut talk = Talk::running(&session());
    talk.hear(json!({ "type": "tool_execution_start", "toolCallId": "c", "toolName": "agent", "args": { "description": "Look" } }));
    let result = json!({ "content": [], "details": { "agentId": "w", "status": "background" } });
    let (events, _) = talk.hear(json!({ "type": "tool_execution_end", "toolCallId": "c", "result": result }));
    let Event::Background(beside) = &events[0] else { panic!("{events:?}") };
    assert_eq!((&*beside[0].id, &*beside[0].description), ("w", "Look"));
    talk.hear(settled());
    talk.does("get_session_stats", json!({}));

    let report = json!({ "customType": "subagent-notification", "details": { "id": "w", "status": "error" } });
    let (events, orders) = talk.hear(json!({ "type": "message_start", "message": report }));
    assert_eq!(events[0], Event::Over { id: "w".into(), state: BackgroundState::Error });
    assert_eq!((&events[1], &*orders[0]), (&Event::Background(vec![]), "get_state"));
    assert!(matches!(&events[2], Event::Begin { text, .. } if text == "Background work finished"));
    // The person may already have asked for something: that waits.
    assert_eq!(talk.tell(prompt("go")).1, [""; 0]);
    talk.does("get_state", state("b", true));
    talk.hear(settled());
    assert_eq!(talk.does("get_session_stats", json!({})).1, ["prompt"]);
}

#[test]
fn a_call_that_leaves_work_running_is_lost_with_pi() {
    let mut talk = Talk::running(&session());
    let call = |id: &str, name: &str, args: Value| json!({ "type": "tool_execution_start", "toolCallId": id, "toolName": name, "args": args });
    talk.hear(call("a", "bash", json!({ "command": "ls" })));
    talk.hear(call("b", "bash", json!({ "command": "serve", "run_in_background": true })));
    talk.hear(call("c", "watch", json!({ "background": true })));
    assert_eq!(talk.pi.lost(), ["serve", "watch"]);
    talk.hear(settled());
    talk.does("get_session_stats", json!({}));
    assert_eq!(talk.pi.lost(), [""; 0]);
}
