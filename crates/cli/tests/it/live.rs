//! What a person changes of a conversation while its turn runs, what that turn makes of it, and an agent that needs
//! another start.

use crate::{
    acp::{SHELL, Scene},
    codex::Set,
    core::{Core, Folder, words},
    stage::Say,
};
use api::{
    messages::{Decision, Part},
    permissions, questions,
    threads::{AboutParams, PermissionMode},
    turns::{StartedOn, TurnStatus},
};
use serde_json::json;
use std::fs;

fn decisions(parts: Vec<Part>) -> Vec<(Option<Decision>, Option<bool>)> {
    let decision = |part| match part {
        Part::Permission { decision, unanswered, .. } => Some((decision, unanswered)),
        _ => None,
    };
    parts.into_iter().filter_map(decision).collect()
}

#[tokio::test]
async fn other_permissions_answer_what_waits_for_one_and_leave_a_question_alone() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let about = || AboutParams { thread_id: Some(thread) };
    let turn = core.prompt(thread, "[permission] [question]").await;
    core.hear::<permissions::Requested>(|_| true).await;
    core.change(thread, json!({ "permissionMode": "acceptEdits" })).await;
    assert_eq!(core.call::<permissions::List>(about()).await.len(), 1, "this mode still asks");

    core.change(thread, json!({ "permissionMode": "yolo" })).await;
    let asked = core.hear::<questions::Asked>(|_| true).await.0;
    assert!(core.call::<permissions::List>(about()).await.is_empty());
    assert_eq!(decisions(core.parts(thread).await), [(Some(Decision::Allow), None)]);

    core.change(thread, json!({ "permissionMode": "default" })).await;
    let waiting = core.call::<questions::List>(about()).await;
    assert_eq!(waiting.iter().map(|question| question.id).collect::<Vec<_>>(), [asked.id]);
    let given = json!({ "threadId": thread, "questionId": asked.id, "optionIds": [asked.options[0].id] });
    core.call::<questions::Answer>(serde_json::from_value(given).unwrap()).await;
    let turn = core.finished(turn.id).await;
    assert_eq!((turn.status, turn.execution.permission_mode), (TurnStatus::Done, PermissionMode::Default));
    core.stop().await;
}

#[tokio::test]
async fn a_prompt_that_waits_runs_under_the_permissions_of_its_moment() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let first = core.prompt(thread, "[permission]").await;
    core.hear::<permissions::Requested>(|_| true).await;
    core.queue_up(thread, "[permission] and then").await;
    core.change(thread, json!({ "permissionMode": "yolo" })).await;
    assert_eq!(core.finished(first.id).await.status, TurnStatus::Done);
    let next = core.next_end(thread).await;
    assert_eq!((next.status, next.execution.permission_mode), (TurnStatus::Done, PermissionMode::Yolo));
    core.stop().await;
}

/// OpenCode reads its permissions between two prompts only.
#[tokio::test]
async fn an_agent_that_cannot_be_told_stops_and_goes_on_with_the_same_turn() {
    let input = json!({ "command": "echo out", "description": "Say out" });
    let script = [vec![Say::Text("I look. "), Say::Call(SHELL, input)], vec![Say::Text("three")]];
    let Some(scene) = Scene::open("opencode", script).await else { return };
    let mut core = scene.core().await;
    let thread = scene.thread(&core).await;
    let turn = core.prompt(thread, "hello").await;
    core.hear::<permissions::Requested>(|_| true).await;
    core.change(thread, json!({ "permissionMode": "yolo" })).await;
    let turn = core.finished(turn.id).await;
    assert_eq!((turn.status, turn.execution.permission_mode), (TurnStatus::Done, PermissionMode::Yolo));
    let said = core.messages(thread).await;
    let first = said[1].parts.iter().map(|part| part.read().unwrap()).collect();
    assert_eq!(decisions(first), [(Some(Decision::Deny), Some(true))]);
    assert_eq!(said.iter().map(|message| words(&message.parts)).collect::<Vec<_>>(), ["hello", "I look. ", "three"]);
    let asked = scene.stage.asked();
    assert!(
        asked.last().unwrap()["messages"].to_string().contains("The user set permission mode to yolo"),
        "{asked:?}"
    );
    core.stop().await;
}

#[tokio::test]
async fn a_running_turn_takes_what_the_person_changes() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    core.change(thread.id, json!({ "effort": "low" })).await;
    let turn = core.prompt(thread.id, "/allow ls").await;
    let asked = core.hear::<permissions::Requested>(|_| true).await.0;
    core.queue_up(thread.id, "next").await;
    core.change(thread.id, json!({ "effort": "high" })).await;
    let thread = core.change(thread.id, json!({ "permissionMode": "yolo" })).await;
    let answered = core.hear::<permissions::Resolved>(|given| given.request_id == asked.id).await;
    assert_eq!((answered.decision, answered.unanswered), (Decision::Allow, None), "the mode answers it");

    let ended = core.finished(turn.id).await;
    let on = ended.execution;
    assert_eq!((ended.status, on.permission_mode), (TurnStatus::Done, PermissionMode::Yolo));
    assert_eq!((on.effort.as_deref(), on.selection_version), (Some("high"), thread.selection_version));
    assert_eq!(on.started_on, Some(StartedOn { effort: Some("low".into()), speed: None }));
    // What waited in the box begins with what is chosen by then.
    let next = core.next_end(thread.id).await.execution;
    assert_eq!((next.effort.as_deref(), next.permission_mode), (Some("high"), PermissionMode::Yolo));
    core.stop().await;
}

#[tokio::test]
async fn a_turn_starts_anew_for_a_mode_its_agent_settles_first() {
    let script = [vec![Say::Text("One "), Say::Hold], vec![Say::Text("Two.")]];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = core.thread_with(&set.folder, "codex").await;
    let turn = core.prompt(thread.id, "count").await;
    core.writes().await;
    let process = set.folder.agent();
    core.change(thread.id, json!({ "permissionMode": "bypassPermissions" })).await;
    let ended = core.finished(turn.id).await;
    assert_eq!((ended.status, ended.execution.permission_mode), (TurnStatus::Done, PermissionMode::BypassPermissions));
    assert_eq!((core.last_words(thread.id).await, set.folder.agent()), ("Two.".into(), process));
    let heard = set.stage.heard();
    assert!(heard.contains("The user set permission mode to bypassPermissions. Resume where you stopped"), "{heard}");
    assert!(heard.contains(r"Request for reference:\n") && heard.contains("count"), "{heard}");
    core.stop().await;
}

/// Two of them can bring its journal up to date at once, and the second one leaves.
#[cfg(unix)]
#[tokio::test]
async fn a_codex_that_cannot_open_its_journal_is_started_again() {
    use std::os::unix::fs::PermissionsExt;

    let Some(set) = Set::open([vec![Say::Text("Here.")]]).await else { return };
    let codex = crate::stage::installed("codex").unwrap();
    let (mine, tries) = (set.folder.path().join("bin/codex"), set.folder.path().join("tries"));
    let script = format!(
        "#!/bin/sh\n\
         case \"$*\" in *app-server*) ;; *) exec {codex:?} \"$@\" ;; esac\n\
         echo x >> {tries:?}\n\
         [ \"$(wc -l < {tries:?})\" -gt 2 ] && exec {codex:?} \"$@\"\n\
         echo 'Error: Failed to initialize SQLite state runtime' >&2\n\
         exit 1\n"
    );
    drop(fs::remove_file(&mine));
    fs::write(&mine, script).unwrap();
    fs::set_permissions(&mine, fs::Permissions::from_mode(0o755)).unwrap();
    let mut core = set.core().await;
    let thread = core.thread_with(&set.folder, "codex").await;
    let ended = core.turn(thread.id, "are you there").await;
    assert_eq!((ended.status, ended.error), (TurnStatus::Done, None));
    assert_eq!(core.last_words(thread.id).await, "Here.");
    core.stop().await;
}
