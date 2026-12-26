//! An agent that closes one of its pipes and stays, writes a line that nothing can hold, or dies of a stop. It speaks
//! each of the three ways that agents have.

use crate::{
    core::{Core, Folder, script, soon},
    providers::describe,
};
use api::{ThreadId, turns::TurnStatus};
use serde_json::json;
use std::fs;

const WAYS: [&str; 3] = ["acp", "codex-appserver", "claude-sdk"];

/// A long line has 40 million letters, more than the host holds for a core. The half of one waits for the test.
const AGENT: &str = r#"
case "$*" in *--max-turns*) exit 1 ;; esac
say() { printf '%s\n' "$1"; }
answer() { say "{\"id\":$id,\"result\":$1}"; }
letters() { head -c "$1" /dev/zero | tr '\0' x; }
while read -r line; do
    id=${line#*'"id":'}
    id=${id%%[,\}]*}
    case "$line" in *'"session/prompt"'*|*'"turn/start"'*|*'"type":"user"'*)
        case "$line" in
            *'closes its output'*) exec >&-; continue ;;
            *'closes its errors'*) exec 2>&- ;;
            *'says nothing'*) continue ;;
            *'a long line'*) letters 40000000; echo ;;
            *'half a line'*)
                letters 20000000
                until [ -e "$0.goes-on" ]; do sleep 0.1; done
                letters 9000000; echo ;;
        esac ;;
    esac
    case "$line" in
        *'"session/cancel"'*) exit 1 ;;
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

/// Puts it there, as `piper`.
pub fn install(folder: &Folder, way: &str) {
    let file = [json!({ "kind": "file", "value": script(&folder.path().join("piper"), AGENT) })];
    describe(folder, "piper", json!(file), json!({ "protocol": way }));
}

async fn open(way: &str) -> (Folder, Core, ThreadId) {
    let folder = Folder::new();
    install(&folder, way);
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

#[tokio::test]
async fn a_line_that_nothing_can_hold_is_left_out() {
    for way in WAYS {
        let (_folder, mut core, thread) = open(way).await;
        let turn = core.prompt(thread, "Write a long line.").await;
        core.done(turn.id).await;
        assert_eq!(core.last_words(thread).await, "Fine.", "{way}");
        core.stop().await;
    }
}

#[tokio::test]
async fn a_core_that_comes_back_inside_such_a_line_leaves_out_the_rest() {
    let (folder, core, thread) = open("acp").await;
    let turn = core.prompt(thread, "Write half a line.").await;
    soon("it is past what can be a line", async || {
        let read = folder.journal().query_row("SELECT data ->> '$.read' FROM runs", (), |row| row.get::<_, i64>(0));
        read.is_ok_and(|read| read > 16 << 20)
    })
    .await;
    core.crash().await;

    let mut core = Core::start(&folder).await;
    fs::write(folder.path().join("piper.goes-on"), "").unwrap();
    assert_eq!(core.finished_since(&turn).await.status, TurnStatus::Done);
    assert_eq!(core.last_words(thread).await, "Fine.");
    core.stop().await;
    let log = fs::read_to_string(folder.data().join("logs/core.ndjson")).unwrap();
    assert!(log.contains("too long to be read") && !log.contains("xxxxxxxx"), "the end of a line is none: {log}");
}
