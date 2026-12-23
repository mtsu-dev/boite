//! The list that Claude Code keeps of what it has to do.

use super::scene;
use crate::stage::Say;
use api::turns::TurnStatus;
use serde_json::{Value, json};
use std::fs;

/// Only its older models have these tools without being asked for.
#[tokio::test]
async fn what_it_has_to_do_is_shown_beside_the_conversation() {
    let add = |title: &str| Say::Call("TaskCreate", json!({ "subject": title, "description": title }));
    let change = |id: &str, status: &str| Say::Call("TaskUpdate", json!({ "taskId": id, "status": status }));
    let script = [
        vec![add("Read the plan")],
        vec![add("Paint the shed")],
        vec![change("1", "completed")],
        vec![change("2", "in_progress")],
        vec![Say::Text("I paint.")],
        vec![change("1", "deleted")],
        vec![Say::Text("Tidy.")],
    ];
    let Some(mut scene) = scene(script).await else { return };
    let file = scene.folder.path().join("home/.claude/settings.json");
    let mut settings: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    settings["env"]["CLAUDE_CODE_ENABLE_TODO_TOOLS"] = json!("1");
    fs::write(&file, settings.to_string()).unwrap();
    assert_eq!(scene.said("paint the shed").await.status, TurnStatus::Done);
    let listed = async |scene: &super::Scene| -> Vec<(Value, Value)> {
        let tasks = scene.core.open(scene.thread.id).await["activity"]["tasks"].take();
        tasks.as_array().unwrap().iter().map(|task| (task["text"].clone(), task["status"].clone())).collect()
    };
    let paint = (json!("Paint the shed"), json!("in_progress"));
    assert_eq!(listed(&scene).await, [(json!("Read the plan"), json!("completed")), paint.clone()]);
    scene.said("tidy the list").await;
    assert_eq!(listed(&scene).await, [paint]);
    scene.core.stop().await;
}
