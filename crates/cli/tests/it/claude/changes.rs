//! What a person changes while it works: with the real program, and with one that a few lines of shell play.

use super::{Scene, bash, scene};
use crate::{
    core::{Core, Folder, script, sh, soon},
    providers::describe,
    stage::Say,
    turns::turns,
};
use api::{
    messages::{Decision, Delta},
    threads::{PermissionMode, Thread},
    turns::{StartedOn, TurnStatus},
};
use serde_json::json;
use std::fs;

/// Claude Code, as far as it can be changed on the way. It works on a prompt until it is stopped, unless it was started
/// with something else than the first one. It names no conversation.
const PLAYED: &str = r#"all="$*"
case "$all" in *--max-turns*) exit 1;; *stream-json*) ;; *) exit 1;; esac
mode=${all##*--permission-mode }
mode=${mode%% *}
effort=${all##*--effort }
effort=${effort%% *}
echo "start $mode $effort" >> "NOTES"
answer() {
    printf '{"type":"control_response","response":{"subtype":"%s","request_id":"%s","error":"no"}}\n' "$1" "$id"
}
finish() {
    echo '{"type":"result","subtype":"success","is_error":false,"result":""}'
}
while read -r line; do
    id=${line##*'"request_id":"'}
    id=${id%%'"'*}
    case "$line" in
        *'"set_permission_mode"'*) echo "asked" >> "NOTES"; MODE;;
        *'"apply_flag_settings"'*) echo "asked" >> "NOTES"; answer error; finish;;
        *'"interrupt"'*) echo "stop" >> "NOTES"; answer success; finish;;
        *'"type":"user"'*)
            case "$line" in
                *"The user set permission mode to acceptEdits."*) echo "go on" >> "NOTES";;
                *) echo "prompt" >> "NOTES";;
            esac
            id=${line##*'"uuid":"'}
            id=${id%%'"'*}
            echo '{"type":"system","subtype":"init","session_id":"s1","model":"default"}'
            printf '{"type":"command_lifecycle","command_uuid":"%s","state":"started"}\n' "$id"
            [ "$mode $effort" = "default low" ] || finish;;
        *) answer success;;
    esac
done"#;

async fn played(mode: &str) -> (Folder, Core, Thread) {
    let folder = Folder::new();
    let notes = sh(&folder.path().join("notes"));
    let program = script(&folder.path().join("played"), &PLAYED.replace("NOTES", &notes).replace("MODE", mode));
    let levels = ["low", "high"].map(|id| json!({ "id": id, "label": id }));
    let model = json!({ "id": "default", "name": "Default", "effort": { "levels": levels, "default": "low" } });
    let more = json!({ "protocol": "claude-sdk", "models": [model] });
    describe(&folder, "played", json!([{ "kind": "file", "value": program }]), more);
    let core = Core::start(&folder).await;
    core.keep_agents().await;
    let thread = core.thread_with(&folder, "played").await;
    let thread = core.change(thread.id, json!({ "effort": "low", "permissionMode": "default" })).await;
    (folder, core, thread)
}

/// What it wrote down.
fn notes(folder: &Folder) -> Vec<String> {
    fs::read_to_string(folder.path().join("notes")).unwrap_or_default().lines().map(String::from).collect()
}

#[tokio::test]
async fn a_mode_that_it_does_not_take_is_for_another_process() {
    for mode in ["answer error", ":"] {
        let (folder, mut core, thread) = played(mode).await;
        let turn = core.prompt(thread.id, "work").await;
        soon("it works", async || notes(&folder).len() == 2).await;
        core.change(thread.id, json!({ "permissionMode": "acceptEdits" })).await;
        if mode == ":" {
            soon("it is asked", async || notes(&folder).len() == 3).await;
            let now = turns(&core, thread.id).await[0].execution.permission_mode;
            assert_eq!(now, PermissionMode::Default, "until it says so");
        }
        let turn = core.finished(turn.id).await;
        assert_eq!((turn.status, turn.error), (TurnStatus::Done, None), "{mode}");
        assert_eq!(turn.execution.permission_mode, PermissionMode::AcceptEdits);
        let expected = ["start default low", "prompt", "asked", "stop", "start acceptEdits low", "go on"];
        assert_eq!(notes(&folder), expected);
        core.stop().await;
    }
}

#[tokio::test]
async fn an_effort_that_it_refuses_is_for_the_next_turn() {
    let (folder, mut core, thread) = played(":").await;
    let turn = core.prompt(thread.id, "work").await;
    soon("it works", async || notes(&folder).len() == 2).await;
    core.change(thread.id, json!({ "effort": "high" })).await;
    let turn = core.finished(turn.id).await;
    assert_eq!((turn.status, turn.execution.effort.as_deref()), (TurnStatus::Done, Some("low")));
    let next = core.turn(thread.id, "again").await;
    assert_eq!((next.status, next.execution.effort.as_deref()), (TurnStatus::Done, Some("high")));
    let expected = ["start default low", "prompt", "asked", "asked", "start default high", "prompt"];
    assert_eq!(notes(&folder), expected);
    core.stop().await;
    let log = fs::read_to_string(folder.data().join("logs/core.ndjson")).unwrap();
    assert!(log.contains("claude: the warm session refused the new setup (no); starting a new one"), "{log}");
}

#[tokio::test]
async fn what_is_chosen_meanwhile_is_taken_at_once() {
    let script =
        [vec![Say::Text("One."), Say::Hold, bash("touch a.txt")], vec![Say::Text("Two.")], vec![Say::Text("Three.")]];
    let Some(mut scene) = scene(script).await else { return };
    let on = |effort: &str, mode: &str| json!({ "effort": effort, "permissionMode": mode });
    scene.choose(json!({ "model": "claude-opus-5-6" })).await;
    scene.choose(on("low", "bypassPermissions")).await;
    let turn = scene.core.prompt(scene.thread.id, "work").await;
    scene.core.hear::<Delta>(|delta| delta.text.contains("One")).await;
    scene.choose(on("high", "default")).await;
    let now = async |scene: &Scene| turns(&scene.core, scene.thread.id).await[0].execution.clone();
    soon("it took both", async || {
        let on = now(&scene).await;
        (on.effort.as_deref(), on.permission_mode) == (Some("high"), PermissionMode::Default)
    })
    .await;
    scene.stage.go_on();
    assert_eq!(scene.decide(Decision::Allow, false).await["command"], "touch a.txt");
    let turn = scene.core.finished(turn.id).await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
    assert_eq!(turn.execution.started_on, Some(StartedOn { effort: Some("low".into()), speed: None }));
    scene.said("again").await;
    let asked = scene.stage.asked();
    let efforts = asked.iter().map(|asked| asked["output_config"]["effort"].clone()).collect::<Vec<_>>();
    // Claude Code 2.1.355 takes an effort at once, and the requests of the turn go on with the old one.
    let [first, _, next] = &efforts[..] else { panic!("{efforts:?}") };
    assert_eq!([first, next], ["low", "high"]);
    scene.core.stop().await;
}
