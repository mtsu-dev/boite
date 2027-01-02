//! What it has to confirm before a prompt goes to it: with the real program, and with one that a few lines of shell play.

use super::{scene, start, told};
use crate::{
    core::{Core, Folder, script, sh, soon},
    providers::describe,
    stage::Say,
};
use api::turns::{self, TurnStatus};
use serde_json::{Value, json};
use std::fs;

const LIMIT: u64 = 200_000;

/// Claude Code, as far as its limit goes. It sums up at `THRESHOLD`, and writes down with which window it starts, and
/// gets a prompt. It names no conversation.
const PLAYED: &str = r#"all="$*"
case "$all" in *--max-turns*) exit 1;; *stream-json*) ;; *) exit 1;; esac
window=none
case "$all" in *autoCompactWindow*)
    window=${all##*autoCompactWindow??}
    window=${window%%[,\}]*}
    echo "start $window" >> "NOTES"
    BEGINS;;
esac
while read -r line; do
    id=${line##*'"request_id":"'}
    id=${id%%'"'*}
    said='{}'
    case "$line" in
        *'"get_context_usage"'*) said="{\"isAutoCompactEnabled\":true,\"autoCompactThreshold\":THRESHOLD}";;
        *'"type":"user"'*)
            echo "prompt $window" >> "NOTES"
            id=${line##*'"uuid":"'}
            id=${id%%'"'*}
            echo '{"type":"system","subtype":"init","session_id":"s1","model":"default","permissionMode":"default"}'
            printf '{"type":"command_lifecycle","command_uuid":"%s","state":"started"}\n' "$id"
            echo '{"type":"result","subtype":"success","is_error":false,"result":""}'
            continue;;
    esac
    printf '{"type":"control_response","response":{"subtype":"success","request_id":"%s","response":%s}}\n' "$id" "$said"
done"#;

async fn played(threshold: &str, begins: &str) -> (Folder, Core) {
    play(Folder::new(), threshold, begins).await
}

async fn play(folder: Folder, threshold: &str, begins: &str) -> (Folder, Core) {
    let notes = sh(&folder.path().join("notes"));
    let text = PLAYED.replace("THRESHOLD", threshold).replace("BEGINS", begins).replace("NOTES", &notes);
    let program = script(&folder.path().join("played"), &text);
    let file = [json!({ "kind": "file", "value": program })];
    describe(&folder, "played", json!(file), json!({ "protocol": "claude-sdk" }));
    let core = Core::start(&folder).await;
    core.set(json!({ "autoCompact": { "tokens": LIMIT, "moments": [] } })).await;
    (folder, core)
}

/// What it wrote down.
fn notes(folder: &Folder) -> Vec<String> {
    fs::read_to_string(folder.path().join("notes")).unwrap().lines().map(String::from).collect()
}

fn log(folder: &Folder) -> String {
    fs::read_to_string(folder.data().join("logs/core.ndjson")).unwrap_or_default()
}

/// A prompt goes ahead of the copy. What a command of its own changes is asked of nobody, so that one comes after it.
#[tokio::test]
async fn it_starts_while_the_files_are_copied_and_is_told_a_prompt() {
    for (said, until, order) in [
        ("hello", "prompt", ["start 233000", "prompt 233000", "copied"]),
        ("/tidy", "start", ["start 233000", "copied", "prompt 233000"]),
    ] {
        // A copy ends once the agent came that far, or gives up on it.
        let git = r#"
            case "$*" in *write-tree*)
                tries=0
                until grep -q UNTIL "NOTES" || [ $tries = 250 ]; do tries=$((tries + 1)); sleep 0.02; done
                echo copied >> "NOTES";;
            esac
            exec "GIT" "$@""#;
        let folder = Folder::new();
        let (notes_at, real) = (sh(&folder.path().join("notes")), sh(&host::locate("git").unwrap()));
        fs::write(&notes_at, "").unwrap();
        let git = git.replace("UNTIL", until).replace("NOTES", &notes_at).replace("GIT", &real);
        script(&folder.path().join("bin/git"), &git);
        let (folder, mut core) = play(folder, "$((window - 33000))", ":").await;
        let thread = core.thread_with(&folder, "played").await.id;
        assert_eq!(core.turn(thread, said).await.status, TurnStatus::Done);
        soon("the copy", async || notes(&folder).len() >= 3).await;
        assert_eq!(notes(&folder)[..3], order, "{said}");
        core.stop().await;
    }
}

#[tokio::test]
async fn a_version_that_keeps_less_free_is_learned_before_the_prompt() {
    let (folder, mut core) = played("$((window - 20000))", ":").await;
    for _ in 0..2 {
        let thread = core.thread_with(&folder, "played").await.id;
        let turn = core.turn(thread, "hello").await;
        assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
    }
    let learned = ["start 233000", "start 220000", "prompt 220000"];
    assert_eq!(notes(&folder), [&learned[..], &["start 220000", "prompt 220000"]].concat(), "and only once");
    core.stop().await;
    assert!(!log(&folder).contains("native compaction"));
}

/// What changes for the others is nothing to it, and to its process.
#[tokio::test]
async fn it_has_the_limit_of_its_kind_of_conversation() {
    let (folder, mut core) = played("$((window - 33000))", ":").await;
    core.keep_agents().await;
    let thread = core.thread_with(&folder, "played").await.id;
    let limit = |tokens: u64| json!({ "tokens": tokens, "moments": [] });
    let of_its_kind = |limit: Value| json!({ "agent": { "autoCompact": limit, "backgroundCompaction": false } });
    for change in [
        json!({ "compactionByType": of_its_kind(limit(300_000)) }),
        json!({ "autoCompact": limit(400_000) }),
        json!({ "compactionByType": {} }),
        json!({ "compactionByType": of_its_kind(Value::Null) }),
    ] {
        core.set(change).await;
        let turn = core.turn(thread, "hello").await;
        assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
    }
    let own = ["start 333000", "prompt 333000", "prompt 333000"];
    assert_eq!(notes(&folder), [&own[..], &["start 433000", "prompt 433000", "prompt none"]].concat());
    core.stop().await;
}

#[tokio::test]
async fn a_limit_that_no_window_has_is_left_to_the_program() {
    let (folder, mut core) = played("100000", ":").await;
    let thread = core.thread_with(&folder, "played").await.id;
    let turn = core.turn(thread, "hello").await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
    assert_eq!(notes(&folder), ["start 233000", "start 333000", "prompt none"]);
    core.stop().await;
    let why = "claude: native compaction cannot use the exact 200000-token threshold (the CLI reports 100000 tokens \
        instead of 200000); keeping the native policy and between-turn fallback";
    assert_eq!(log(&folder).matches(why).count(), 1);
}

#[tokio::test]
async fn a_prompt_stopped_before_it_confirms_is_never_told() {
    let (folder, mut core) = played("$((window - 33000))", "while [ ! -e \"NOTES.go\" ]; do sleep 0.1; done").await;
    let thread = core.thread_with(&folder, "played").await.id;
    let first = core.prompt(thread, "first").await;
    soon("it starts", async || folder.path().join("notes").exists()).await;
    core.call::<turns::Stop>(turns::StopParams { thread_id: thread, expected_turn_id: Some(first.id) }).await;
    assert_eq!(core.finished(first.id).await.status, TurnStatus::Stopped);
    fs::write(folder.path().join("notes.go"), "").unwrap();
    assert_eq!(core.turn(thread, "second").await.status, TurnStatus::Done);
    let told = notes(&folder).into_iter().filter(|note| note.starts_with("prompt"));
    assert_eq!(told.collect::<Vec<_>>(), ["prompt 233000"]);
    core.stop().await;
}

#[tokio::test]
async fn a_program_that_ends_before_it_confirms_ends_the_turn() {
    let (folder, mut core) = played("100000", "echo 'no room here' >&2; exit 3").await;
    let thread = core.thread_with(&folder, "played").await.id;
    let turn = core.turn(thread, "hello").await;
    assert_eq!(turn.error.as_deref(), Some("the played agent exited with code 3: no room here"));
    assert_eq!(notes(&folder), ["start 233000"]);
    core.stop().await;
}

/// As when a thousand agents start at once: the others end, and then there is room.
#[tokio::test]
async fn an_agent_that_the_system_has_no_room_for_starts_once_it_has() {
    let full = "if [ \"$(grep -c start 'NOTES')\" -lt 3 ]; then
        echo 'failed to spawn thread: Resource temporarily unavailable (os error 11)' >&2; exit 101; fi";
    let (folder, mut core) = played("$((window - 33000))", full).await;
    let thread = core.thread_with(&folder, "played").await.id;
    let turn = core.turn(thread, "hello").await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Done, None), "one turn, which waited");
    assert_eq!(notes(&folder), ["start 233000", "start 233000", "start 233000", "prompt 233000"]);
    core.stop().await;
}

#[tokio::test]
async fn it_has_the_limit_of_the_person() {
    let script = ["Nice to meet you.", "You are Ada."].map(|text| vec![Say::Text(text)]);
    let Some(mut scene) = scene(script).await else { return };
    scene.core.set(json!({ "autoCompact": { "tokens": LIMIT, "moments": [] } })).await;
    assert_eq!(scene.said("My name is Ada").await.error, None);
    scene.core.stop().await;

    // One that has lost the conversation ends before it says anything of its limit.
    scene.folder.lose("00000000-0000-4000-8000-000000000000");
    scene.core = start(&scene.folder, &scene.stage).await;
    scene.core.subscribe(scene.thread.id).await;
    let turn = scene.said("Who am I?").await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
    assert!(told(&scene.stage.asked()[1]).contains("My name is Ada"));
    scene.core.stop().await;
    assert!(!log(&scene.folder).contains("native compaction"), "{}", log(&scene.folder));
}

#[tokio::test]
async fn another_process_turns_fast() {
    let script = ["One.", "Two.", "Three."].map(|text| vec![Say::Text(text)]);
    let Some(mut scene) = scene(script).await else { return };
    scene.core.keep_agents().await;
    scene.said("one").await;
    scene.choose(json!({ "model": "claude-fable-5-2" })).await;
    scene.said("two").await;
    let process = scene.folder.agent();
    scene.choose(json!({ "speed": "fast" })).await;
    let turn = scene.said("three").await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
    assert_ne!(scene.folder.agent(), process, "not every account goes faster for being asked");
    let speeds = scene.stage.asked().iter().map(|asked| asked["speed"].clone()).collect::<Vec<_>>();
    assert_eq!(speeds, [Value::Null, Value::Null, json!("fast")]);
    scene.core.stop().await;
}
