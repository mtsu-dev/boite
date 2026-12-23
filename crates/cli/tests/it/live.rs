//! What a person chooses while a turn runs, and what that turn makes of it.

use crate::{
    acp::{SHELL, Scene},
    core::{Core, Folder, words},
    stage::Say,
};
use api::{
    messages::{Decision, Part},
    permissions, questions,
    threads::{AboutParams, PermissionMode},
    turns::TurnStatus,
};
use serde_json::json;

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
        asked.last().unwrap()["messages"].to_string().contains("The user set permission mode to yolo."),
        "{asked:?}"
    );
    core.stop().await;
}
