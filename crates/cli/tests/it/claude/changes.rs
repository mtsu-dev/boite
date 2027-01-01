//! What a person changes while it works: with the real program, and with one that a few lines of shell play.

use super::{Scene, bash, scene};
use crate::{
    ahead::{look, none, ready},
    core::{Core, Folder, script, sh, soon},
    providers::describe,
    stage::Say,
    turns::turns,
};
use api::{
    messages::{Decision, Delta},
    threads::{PermissionMode, Thread},
    turns::{Steer, TurnStatus},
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
        *'"apply_flag_settings"'*) echo "asked" >> "NOTES"; answer error;;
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
done
END"#;

/// One that does this with another mode, and that before it ends.
async fn played(mode: &str, end: &str) -> (Folder, Core, Thread) {
    let folder = Folder::new();
    let notes = sh(&folder.path().join("notes"));
    let program = script(
        &folder.path().join("played"),
        &PLAYED.replace("NOTES", &notes).replace("MODE", mode).replace("END", end),
    );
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
        let (folder, mut core, thread) = played(mode, "").await;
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
async fn none_comes_after_a_stop_for_whoever_only_reads() {
    let (folder, mut core, thread) = played(":", "sleep 1").await;
    look(&core, Some(thread.id), false).await;
    ready(&folder, thread.id).await;
    let turn = core.prompt(thread.id, "work").await;
    soon("it works", async || notes(&folder).len() == 2).await;
    // It did not say yet whether it takes this, and no turn can be given to it until it does.
    core.change(thread.id, json!({ "permissionMode": "acceptEdits" })).await;
    soon("it is asked", async || notes(&folder).len() == 3).await;
    core.stop_turn(&turn).await;
    none(&folder, thread.id).await;
    core.change(thread.id, json!({ "permissionMode": "default" })).await;
    let turn = core.prompt(thread.id, "work").await;
    soon("the next one works", async || notes(&folder).len() == 6).await;
    core.stop_turn(&turn).await;
    // It is still leaving, and this prompt waits for another one.
    let turn = core.prompt(thread.id, "work").await;
    core.stop_turn(&turn).await;
    none(&folder, thread.id).await;
    core.stop().await;
}

#[cfg(unix)]
#[tokio::test]
async fn none_comes_for_a_turn_that_is_stopped_as_its_agent_is_asked_for() {
    let (folder, mut core, thread) = played(":", "").await;
    look(&core, Some(thread.id), false).await;
    ready(&folder, thread.id).await;
    // Whoever looks whether git still puts files in the folder reads this, and waits for as long as it is held.
    let own = folder.path().join("own");
    let (next, locked) = (own.join("next"), own.join("locked"));
    fs::create_dir(&own).unwrap();
    fs::write(std::path::Path::new(&thread.cwd).join(".git"), format!("gitdir: {}", own.display())).unwrap();
    let close = || {
        assert!(std::process::Command::new("mkfifo").arg(&next).status().unwrap().success());
        fs::rename(&next, &locked).unwrap();
    };
    let held = async || {
        let locked = locked.clone();
        let opens = host::task::spawn_blocking(move || fs::OpenOptions::new().write(true).open(locked));
        opens.await.unwrap().unwrap()
    };
    close();
    let turn = core.prompt(thread.id, "work").await;
    // The first look is for the folder of the turn, and the next one for its agent.
    let first = held().await;
    close();
    drop(first);
    let second = held().await;
    fs::remove_file(&locked).unwrap();

    core.stop_turn(&turn).await;
    none(&folder, thread.id).await;
    // That look goes on, for a turn that is over by now.
    drop(second);
    none(&folder, thread.id).await;
    core.stop().await;
}

#[tokio::test]
async fn an_effort_that_it_refuses_is_for_another_process() {
    let (folder, mut core, thread) = played(":", "").await;
    core.change(thread.id, json!({ "permissionMode": "acceptEdits" })).await;
    for effort in ["low", "high"] {
        core.change(thread.id, json!({ "effort": effort })).await;
        let turn = core.turn(thread.id, "work").await;
        assert_eq!((turn.status, turn.execution.effort.as_deref()), (TurnStatus::Done, Some(effort)));
    }
    let expected = ["start acceptEdits low", "prompt", "asked", "start acceptEdits high", "prompt"];
    assert_eq!(notes(&folder), expected);
    core.stop().await;
    let log = fs::read_to_string(folder.data().join("logs/core.ndjson")).unwrap();
    assert!(log.contains("claude: the warm session refused the new setup (no); starting a new one"), "{log}");
}

#[tokio::test]
async fn it_may_do_less_at_once_and_thinks_harder_from_the_next_turn_on() {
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
    soon("it asks first", async || now(&scene).await.permission_mode == PermissionMode::Default).await;
    let more = json!({ "threadId": scene.thread.id, "turnId": turn.id, "prompt": "more", "clientRequestId": "more" });
    let more = scene.core.ask::<Steer>(more).await;
    assert!(!more.accepted, "what is said on the new effort is for the turn that has it");
    scene.stage.go_on();
    assert_eq!(scene.decide(Decision::Allow, false).await["command"], "touch a.txt");
    let turn = scene.core.finished(turn.id).await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
    assert_eq!((turn.execution.effort.as_deref(), turn.execution.started_on), (Some("low"), None));
    scene.said("again").await;
    let asked = scene.stage.asked();
    let efforts = asked.iter().map(|asked| asked["output_config"]["effort"].clone()).collect::<Vec<_>>();
    assert_eq!(efforts, ["low", "low", "high"]);
    scene.core.stop().await;
}

#[tokio::test]
async fn it_goes_no_longer_fast_from_the_next_request_on() {
    let script = [vec![Say::Text("One."), Say::Hold, bash("true")], vec![Say::Text("Two.")], vec![Say::Text("Three.")]];
    let Some(mut scene) = scene(script).await else { return };
    scene.core.keep_agents().await;
    scene.choose(json!({ "model": "claude-fable-5-2" })).await;
    scene.choose(json!({ "speed": "fast", "permissionMode": "bypassPermissions" })).await;
    let turn = scene.core.prompt(scene.thread.id, "work").await;
    scene.core.hear::<Delta>(|delta| delta.text.contains("One")).await;
    scene.choose(json!({ "speed": null })).await;
    let now = async |scene: &Scene| turns(&scene.core, scene.thread.id).await[0].execution.speed.clone();
    soon("it says that it took it", async || now(&scene).await.is_none()).await;
    scene.stage.go_on();
    assert_eq!(scene.core.finished(turn.id).await.status, TurnStatus::Done);
    scene.said("again").await;
    let speeds = scene.stage.asked().iter().map(|asked| asked["speed"].clone()).collect::<Vec<_>>();
    assert_eq!(speeds, [json!("fast"), json!(null), json!(null)]);
    scene.core.stop().await;
}
