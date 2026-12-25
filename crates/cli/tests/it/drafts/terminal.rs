//! What a person sends from a terminal, which shows no queue.

use crate::{
    commands::boite,
    core::{Core, Folder},
};
use api::{
    composer::{self, Standing},
    projects, questions,
};
use serde_json::json;

#[tokio::test]
async fn a_goal_typed_in_a_terminal_is_set() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    let say = |text: &str| boite(&folder, &["thread", "send", &id.to_string(), text, "--request-id", "one"]);
    let lacking = boite(&folder, &["thread", "send", &id.to_string(), "/goal"]).unwrap_err();
    assert!(lacking.contains("/goal"), "{lacking}");
    let goal = "/goal win\n/ask how?\n/tool look";
    assert_eq!(say(goal).unwrap(), "request: one\nstatus: sent");
    core.hear::<questions::Asked>(|_| true).await;
    assert_eq!(say(goal).unwrap(), "request: one\nstatus: sent", "it is set once");
    let goal = core.open(id).await["activity"]["goal"].clone();
    assert_eq!((&goal["status"], &goal["iterations"]), (&json!("active"), &json!(1)), "{goal}");

    let private = core.incognito("echo").await.id;
    let asked = json!({ "threadId": private, "prompt": "/loop 1x Secret plan", "clientRequestId": "two" });
    assert_eq!(core.ask::<composer::Enqueue>(asked).await.status, Standing::Sent);
    core.next_end(private).await;
    assert_eq!(core.open(private).await["activity"]["loop"]["prompt"], "Secret plan");
    core.stop().await;
}

#[tokio::test]
async fn nothing_is_sent_in_an_archived_project() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    core.ask::<projects::Archive>(json!({ "projectId": thread.project_id })).await;
    let refused = boite(&folder, &["thread", "send", &thread.id.to_string(), "Hello"]).unwrap_err();
    assert!(refused.contains("is archived"), "{refused}");
    assert!(core.said(thread.id).await.is_empty());
    core.stop().await;
}
