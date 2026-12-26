//! What becomes of agents at work when the gateway gets another key. A few lines of shell play Claude Code: they write
//! down the key they start with and what they are told, and leave something running.

use super::alone::lead_with;
use crate::{
    core::{Core, Folder, script, sh},
    providers::describe,
    stage::Stage,
};
use api::turns::TurnStatus;
use serde_json::json;
use std::fs;

const PLAYED: &str = r#"all="$*"
case "$all" in *--max-turns*) exit 1;; *stream-json*) ;; *) exit 1;; esac
key="$ANTHROPIC_AUTH_TOKEN"
echo "starts with $key" >> "NOTES"
says() { printf '{"type":"%s","session_id":"s1",%s}\n' "$1" "$2"; }
while read -r line; do
    case "$line" in
        *'"type":"user"'*)
            uuid=${line##*'"uuid":"'}
            says command_lifecycle '"state":"started","command_uuid":"'"${uuid%%'"'*}"'"'
            says system '"subtype":"init","model":"default","permissionMode":"default"'
            if grep -q "refused $key" "NOTES.gateway"; then
                echo "refused with $key" >> "NOTES"
                says assistant '"error":"authentication_failed","message":{"content":[{"type":"text","text":"No such key"}]}'
                says result '"subtype":"success","is_error":true,"api_error_status":401,"result":"No such key"'
                continue
            fi
            echo "answers with $key" >> "NOTES"
            [ "$key" = key-one ] &&
                says system '"subtype":"background_tasks_changed","tasks":[{"task_id":"b1","task_type":"local_bash","description":"the build"}]'
            says assistant '"parent_tool_use_id":null,"message":{"id":"m1","role":"assistant","content":[{"type":"text","text":"The answer."}]}'
            says result '"subtype":"success","is_error":false,"result":""'
            continue;;
    esac
    id=${line##*'"request_id":"'}
    said='{"models":[{"value":"claude-played-1","displayName":"Played 1","description":""}]}'
    printf '{"type":"control_response","response":{"subtype":"success","request_id":"%s","response":%s}}\n' "${id%%'"'*}" "$said"
done"#;

#[tokio::test]
async fn work_left_running_outlasts_a_key_until_it_is_refused() {
    let (folder, gateway) = (Folder::new(), Stage::open([]).await);
    let notes = folder.path().join("notes");
    let refuses = folder.path().join("notes.gateway");
    fs::write(&refuses, "").unwrap();
    let program = script(&folder.path().join("played"), &PLAYED.replace("NOTES", &sh(&notes)));
    let file = [json!({ "kind": "file", "value": program })];
    describe(&folder, "played", json!(file), json!({ "protocol": "claude-sdk" }));
    let mut core = Core::start(&folder).await;
    lead_with(&core, &gateway, "cliproxyapi", "key-one").await;
    let thread = core.thread_with(&folder, "played").await.id;
    let noted = || fs::read_to_string(&notes).unwrap().lines().map(String::from).collect::<Vec<_>>();

    assert_eq!(core.turn(thread, "Build it.").await.status, TurnStatus::Done);
    lead_with(&core, &gateway, "cliproxyapi", "key-two").await;
    assert_eq!(core.turn(thread, "How far is it?").await.status, TurnStatus::Done);
    assert_eq!(noted(), ["starts with key-one", "answers with key-one", "answers with key-one"]);

    fs::write(&refuses, "refused key-one").unwrap();
    let turn = core.turn(thread, "And now?").await;
    assert_eq!((turn.status, turn.error.as_deref()), (TurnStatus::Done, None));
    assert_eq!(noted()[3..], ["refused with key-one", "starts with key-two", "answers with key-two"]);
    let page = core.open(thread).await.to_string();
    assert!(page.contains("the build"), "it says what went with the old key: {page}");
    core.stop().await;
}

#[tokio::test]
async fn an_agent_that_an_older_core_started_goes_on() {
    let folder = Folder::new();
    let notes = folder.path().join("notes");
    fs::write(folder.path().join("notes.gateway"), "").unwrap();
    let program = script(&folder.path().join("played"), &PLAYED.replace("NOTES", &sh(&notes)));
    let file = [json!({ "kind": "file", "value": program })];
    describe(&folder, "played", json!(file), json!({ "protocol": "claude-sdk" }));
    let mut core = Core::start(&folder).await;
    core.keep_agents().await;
    let thread = core.thread_with(&folder, "played").await.id;
    assert_eq!(core.turn(thread, "Build it.").await.status, TurnStatus::Done);
    core.crash().await;
    // It had one hash for all the variables, which is that of the others where there is no gateway.
    let saved = folder.journal().execute("UPDATE runs SET data = json_remove(data, '$.key')", []).unwrap();
    assert_eq!(saved, 1);
    let mut core = Core::reopen(&folder, thread).await;
    assert_eq!(core.turn(thread, "How far is it?").await.status, TurnStatus::Done);
    let noted = fs::read_to_string(&notes).unwrap();
    assert_eq!(noted.lines().collect::<Vec<_>>(), ["starts with ", "answers with ", "answers with "]);
    core.stop().await;
}
