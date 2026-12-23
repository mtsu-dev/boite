//! The real agents call a tool.

use super::{KEY, log, notes};
use crate::{
    acp,
    claude::{self, Scene},
    codex,
    core::{Core, Folder},
    stage::{Say, Stage},
};
use api::{ThreadId, turns::TurnStatus};

use serde_json::json;

/// A real agent called the tool of the notes, and its model read what the tool said.
async fn has_read(core: &mut Core, folder: &Folder, stage: &Stage, thread: ThreadId) {
    core.change(thread, json!({ "permissionMode": "bypassPermissions" })).await;
    let turn = core.turn(thread, "What does the note say?").await;
    assert_eq!((turn.status, &turn.error), (TurnStatus::Done, &None));
    let heard = stage.asked().last().unwrap().to_string();
    assert_eq!(log(folder), ["start", "call"], "{heard}");
    assert!(heard.contains("The note says 1789, from ") && !heard.contains(KEY), "{heard}");
}

#[tokio::test]
async fn claude_code_calls_a_tool() {
    let tool = "mcp__boite-managed-notes__read_note";
    let look = Say::Call("ToolSearch", json!({ "query": format!("select:{tool}"), "max_results": 1 }));
    let script = [vec![look], vec![Say::Call(tool, json!({ "title": "one" }))], vec![Say::Text("It says 1789.")]];
    let Some(Scene { folder, stage, mut core, thread }) = claude::scene(script).await else { return };
    notes(&core, &folder).await;
    has_read(&mut core, &folder, &stage, thread.id).await;
}

#[tokio::test]
async fn codex_calls_a_tool() {
    let read = Say::Call("mcp__boite_managed_notes/read_note", json!({ "title": "one" }));
    let Some(set) = codex::Set::open([vec![read], vec![Say::Text("It says 1789.")]]).await else { return };
    let mut core = set.core().await;
    notes(&core, &set.folder).await;
    let thread = core.thread_with(&set.folder, "codex").await.id;
    has_read(&mut core, &set.folder, &set.stage, thread).await;
}

#[tokio::test]
async fn opencode_calls_a_tool() {
    // A version that only runs tools from a program of the model's does so with this call too.
    let read = Say::Call("boite-managed-notes_read_note", json!({ "title": "one" }));
    let script = [vec![read], vec![Say::Text("It says 1789.")]];
    let Some(scene) = acp::Scene::open("opencode", script).await else { return };
    let mut core = scene.core().await;
    notes(&core, &scene.folder).await;
    let thread = scene.thread(&core).await;
    has_read(&mut core, &scene.folder, &scene.stage, thread).await;
}
