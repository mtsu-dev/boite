//! An agent that closes one of its pipes and stays. It speaks each of the three ways that agents have.

use crate::{
    core::{Core, Folder, script},
    providers::describe,
};
use api::{ThreadId, turns::TurnStatus};
use serde_json::json;

const WAYS: [&str; 3] = ["acp", "codex-appserver", "claude-sdk"];

const AGENT: &str = r#"
case "$*" in *--max-turns*) exit 1 ;; esac
say() { printf '%s\n' "$1"; }
answer() { say "{\"id\":$id,\"result\":$1}"; }
while read -r line; do
    id=${line#*'"id":'}
    id=${id%%[,\}]*}
    case "$line" in *'"session/prompt"'*|*'"turn/start"'*|*'"type":"user"'*)
        case "$line" in
            *'closes its output'*) exec >&-; continue ;;
            *'closes its errors'*) exec 2>&- ;;
        esac ;;
    esac
    case "$line" in
        *'"method":"initialize"'*) answer '{"protocolVersion":1,"agentCapabilities":{}}' ;;
        *'"session/new"'*) answer '{"sessionId":"s"}' ;;
        *'"session/prompt"'*)
            said='"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Fine."}'
            say "{\"method\":\"session/update\",\"params\":{\"sessionId\":\"s\",\"update\":{$said}}}"
            answer '{"stopReason":"end_turn"}' ;;
        *'"thread/start"'*) answer '{"thread":{"id":"t"},"model":"m"}' ;;
        *'"turn/start"'*)
            answer '{"turn":{"id":"u"}}'
            said='"item":{"type":"agentMessage","id":"m","text":"Fine."}'
            say "{\"method\":\"item/completed\",\"params\":{\"threadId\":\"t\",\"turnId\":\"u\",$said}}"
            say '{"method":"turn/completed","params":{"threadId":"t","turn":{"id":"u","status":"completed"}}}' ;;
        *'"type":"user"'*)
            id=${line##*'"uuid":"'}
            say '{"type":"system","subtype":"init","session_id":"s","model":"default"}'
            say "{\"type\":\"command_lifecycle\",\"command_uuid\":\"${id%%\"*}\",\"state\":\"started\"}"
            said='"id":"m","role":"assistant","model":"default","content":[{"type":"text","text":"Fine."}]'
            say "{\"type\":\"assistant\",\"session_id\":\"s\",\"message\":{$said}}"
            say '{"type":"result","subtype":"success","is_error":false,"result":"Fine."}' ;;
        *'"control_request"'*)
            id=${line##*'"request_id":"'}
            said="\"subtype\":\"success\",\"request_id\":\"${id%%\"*}\",\"response\":{}"
            say "{\"type\":\"control_response\",\"response\":{$said}}" ;;
        *'"id":'*) answer '{}' ;;
    esac
done"#;

async fn open(way: &str) -> (Folder, Core, ThreadId) {
    let folder = Folder::new();
    let file = [json!({ "kind": "file", "value": script(&folder.path().join("piper"), AGENT) })];
    describe(&folder, "piper", json!(file), json!({ "protocol": way }));
    let core = Core::start(&folder).await;
    core.keep_agents().await;
    let thread = core.thread_with(&folder, "piper").await.id;
    (folder, core, thread)
}

#[tokio::test]
async fn an_agent_that_closes_its_output_and_stays_ends_with_its_turn() {
    for way in WAYS {
        let (_folder, mut core, thread) = open(way).await;
        let turn = core.prompt(thread, "This one closes its errors.").await;
        core.done(turn.id).await;
        assert_eq!(core.last_words(thread).await, "Fine.", "{way}: nobody needs them");
        let turn = core.turn(thread, "This one closes its output.").await;
        let why = turn.error.unwrap_or_default();
        assert!(turn.status == TurnStatus::Error && why.contains("closed its output"), "{way}: {why}");
        core.stop().await;
    }
}
