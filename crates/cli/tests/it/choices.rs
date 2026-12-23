//! What a conversation is made with and runs on, and what is said about a choice that cannot be.

use crate::core::{Core, Folder, write};
use api::{
    code,
    threads::{Create, Remove, Thread, Update},
};
use serde_json::{Value, json};
use std::path::Path;

/// What another conversation like this one is asked for with.
fn like(thread: &Thread, more: &Value) -> Value {
    let mut asked =
        json!({ "projectId": thread.project_id, "providerId": thread.provider_id, "accountId": thread.account_id });
    asked.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    asked
}

#[tokio::test]
async fn a_model_a_level_and_a_speed_are_those_of_the_account() {
    let folder = Folder::new();
    folder.offers("pair", &["one", "other"]);
    let core = Core::start(&folder).await;
    let thread = core.thread_with(&folder, "pair").await;
    let cases = [
        (json!({ "model": "none" }), "model", json!(["one", "other"])),
        (json!({ "model": "one", "effort": "none" }), "effort", json!(["low", "high"])),
        (json!({ "model": "one", "speed": "none" }), "speed", json!(["fast"])),
    ];
    for (choice, field, expected) in cases {
        let made = core.refused::<Create>(like(&thread, &choice)).await;
        let mut changed = choice.clone();
        changed["threadId"] = json!(thread.id);
        for refused in [made, core.refused::<Update>(changed).await] {
            let data = refused.data.unwrap();
            assert_eq!((refused.code, &data["field"], &data["expected"]), (code::REFUSED, &json!(field), &expected));
            assert_eq!(data[field], choice[field], "{data}");
        }
    }

    // A speed goes by its label too, and neither it nor the level follows to another model.
    let row = core.change(thread.id, json!({ "model": "other", "effort": "low", "speed": "Fast" })).await;
    assert_eq!((row.effort.as_deref(), row.speed.as_deref()), (Some("low"), Some("fast")));
    let next = core.change(thread.id, json!({ "model": "one" })).await;
    assert_eq!((next.effort, next.speed), (None, None));
    assert_eq!(next.selection_version, row.selection_version + 1);
    let late = json!({ "threadId": thread.id, "model": "other", "expectedSelectionVersion": row.selection_version });
    let refused = core.refused::<Update>(late).await;
    assert_eq!((refused.code, refused.data.unwrap()["threadId"].take()), (code::REFUSED, json!(thread.id)));
    core.stop().await;
}

#[tokio::test]
async fn an_answer_that_was_lost_is_asked_for_again() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let asked = like(&core.thread(&folder).await, &json!({ "title": "Once", "clientRequestId": "a-request" }));
    let made = core.ask::<Create>(asked.clone()).await.read().unwrap();
    assert_eq!(core.ask::<Create>(asked.clone()).await.read().unwrap().id, made.id);
    let mut other = asked.clone();
    other["title"] = json!("Twice");
    let refused = core.refused::<Create>(other).await;
    assert_eq!((refused.code, refused.data.unwrap()["field"].take()), (code::REFUSED, json!("clientRequestId")));
    core.ask::<Remove>(json!({ "threadId": made.id })).await;
    let data = core.refused::<Create>(asked).await.data.unwrap();
    assert_eq!((&data["reason"], &data["threadId"]), (&json!("deleted"), &json!(made.id)));
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_works_inside_its_project() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    write(Path::new(&thread.cwd), "src/main.ts", "");
    let inside = core.ask::<Create>(like(&thread, &json!({ "cwd": "src" }))).await.read().unwrap();
    assert_eq!(Path::new(&inside.cwd), Path::new(&thread.cwd).join("src"));
    let at_its_root = core.ask::<Create>(like(&thread, &json!({ "cwd": thread.cwd }))).await.read().unwrap();
    assert_eq!(at_its_root.cwd, thread.cwd);
    for cwd in ["..", "nowhere", "src/main.ts"] {
        let refused = core.refused::<Create>(like(&thread, &json!({ "cwd": cwd }))).await;
        let data = refused.data.unwrap();
        assert_eq!((refused.code, &data["field"], &data["cwd"]), (code::REFUSED, &json!("cwd"), &json!(cwd)));
    }
    core.stop().await;
}
