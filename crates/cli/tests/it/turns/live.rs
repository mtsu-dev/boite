//! What a person changes of a conversation while its turn runs.

use super::turns;
use crate::core::{Core, Folder, holds, soon};
use api::{
    messages::{Decision, Role},
    permissions::{Requested, Resolved},
    questions::Asked,
    threads::PermissionMode,
    turns::{StartedOn, Stop, StopParams, Switched, TurnStatus},
};
use serde_json::json;

#[tokio::test]
async fn an_effort_reaches_the_turn_that_runs() {
    let folder = Folder::new();
    folder.offers("pair", &["one"]);
    let mut core = Core::start(&folder).await;
    let thread = core.thread_with(&folder, "pair").await.id;
    core.change(thread, json!({ "effort": "low" })).await;
    let turn = core.prompt(thread, "/ask Which one?").await;
    let Asked(asked) = core.hear::<Asked>(|_| true).await;
    let now = async || turns(&core, thread).await[0].execution.clone();

    for (effort, speed) in [("high", None), ("low", Some("fast"))] {
        let version = core.change(thread, json!({ "effort": effort, "speed": speed })).await.selection_version;
        soon("the turn is on it", async || now().await.effort.as_deref() == Some(effort)).await;
        let on = now().await;
        assert_eq!((on.speed.as_deref(), on.selection_version), (speed, version));
        assert_eq!(
            on.started_on,
            Some(StartedOn { effort: Some("low".into()), speed: None }),
            "said once, as it began"
        );
    }
    core.reply(&asked, "this one").await;
    let done = core.finished(turn.id).await;
    assert_eq!((done.status, done.execution.effort.as_deref()), (TurnStatus::Done, Some("low")));

    // The conversation said `low` until here.
    let switch = core.turn(thread, "next").await.switched.unwrap();
    let sides = [&switch.from, &switch.to].map(|side| (side.effort.as_deref(), side.speed.as_deref()));
    assert_eq!(sides, [(Some("low"), None), (Some("low"), Some("fast"))]);
    core.stop().await;
}

#[tokio::test]
async fn an_effort_chosen_before_the_agent_is_told_is_what_it_starts_on() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.change(thread, json!({ "effort": "low" })).await;
    core.turn(thread, "first").await;
    let turn = core.prompt(thread, "/busy No room.").await;
    soon("it waits for room", async || core.row(thread).await.retry.is_some()).await;
    core.change(thread, json!({ "effort": "high" })).await;
    let told = core.hear::<Switched>(|_| true).await;
    assert_eq!((told.turn_id, told.effort), (turn.id, Some(Some("high".into()))));
    assert_eq!(told.switched.unwrap().from.effort.as_deref(), Some("low"));
    let on = turns(&core, thread).await.pop().unwrap().execution;
    assert_eq!((on.effort.as_deref(), on.started_on), (Some("high"), None));
    core.stop().await;
}

#[tokio::test]
async fn other_permissions_reach_the_turn_that_runs() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let turn = core.prompt(thread, "/allow ls\n/allow pwd").await;
    let Requested(asked) = core.hear::<Requested>(|_| true).await;
    core.change(thread, json!({ "permissionMode": "yolo" })).await;
    let answered = core.hear::<Resolved>(|_| true).await;
    assert_eq!((answered.request_id, answered.decision), (asked.id, Decision::Allow));
    let done = core.finished(turn.id).await;
    assert_eq!((done.status, done.execution.permission_mode), (TurnStatus::Done, PermissionMode::Yolo));
    assert_eq!(core.last_words(thread).await, "allowed\nallowed\n", "the second was not even asked");
    core.stop().await;
}

#[tokio::test]
async fn an_agent_that_takes_no_other_permissions_comes_back_with_them() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let turn = core.prompt(thread, "/alone\n/allow ls").await;
    core.hear::<Requested>(|_| true).await;
    core.change(thread, json!({ "permissionMode": "acceptEdits" })).await;
    // It asks again, under the last ones only.
    core.hear::<Requested>(|_| true).await;
    core.change(thread, json!({ "permissionMode": "yolo" })).await;
    let done = core.finished(turn.id).await;
    assert_eq!((done.status, done.execution.permission_mode), (TurnStatus::Done, PermissionMode::Yolo));
    let told = "The user set permission mode to yolo. Resume where you stopped, keeping later instructions.";
    holds(&core.last_words(thread).await, &[told, "Request for reference:", "allowed"]);
    let messages = core.messages(thread).await;
    let prompts = messages.iter().filter(|message| message.head.role != Role::Assistant).count();
    assert_eq!((prompts, turns(&core, thread).await.len()), (1, 1), "a person sees one prompt and one turn");

    // Whoever stops it meanwhile has it stay so.
    core.change(thread, json!({ "permissionMode": "default" })).await;
    let turn = core.prompt(thread, "/alone\n/allow ls").await;
    core.hear::<Requested>(|_| true).await;
    core.change(thread, json!({ "permissionMode": "yolo" })).await;
    core.call::<Stop>(StopParams { thread_id: thread, expected_turn_id: Some(turn.id) }).await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Stopped);
    core.stop().await;
}
