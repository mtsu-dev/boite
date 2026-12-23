//! The real agents call a tool.

use super::{KEY, PROGRAM, log, notes};
use crate::{
    acp,
    claude::{self, Scene, told},
    codex,
    core::{Core, Folder},
    stage::{Say, Stage},
};
use api::{ThreadId, turns::TurnStatus};
use serde_json::json;
use std::fs;

/// A real agent called the tool of the notes, which it had started once, and its model read what the tool said.
async fn has_read(core: &mut Core, folder: &Folder, stage: &Stage, thread: ThreadId) {
    reads(core, stage, thread).await;
    assert_eq!(log(folder), ["start", "call"]);
}

/// What the tool says reaches the model.
async fn reads(core: &mut Core, stage: &Stage, thread: ThreadId) {
    core.change(thread, json!({ "permissionMode": "bypassPermissions" })).await;
    let turn = core.turn(thread, "What does the note say?").await;
    assert_eq!((turn.status, &turn.error), (TurnStatus::Done, &None));
    let heard = stage.asked().last().unwrap().to_string();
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

/// The program of the notes is in the person's own file of Claude: it goes through this core too. It starts once for its
/// tools to be known, and then when it is called, not with every agent. What that file gives it was never lent through
/// Boite, and is not hidden.
#[tokio::test]
async fn claude_code_calls_a_tool_of_its_own_file() {
    let read = Say::Call("mcp__my_notes__read_note", json!({ "title": "one" }));
    let look = Say::Call("ToolSearch", json!({ "query": "select:mcp__my_notes__read_note", "max_results": 1 }));
    let script = [vec![Say::Text("Hello.")], vec![look], vec![read], vec![Say::Text("It says 1789.")]];
    let Some(Scene { folder, stage, mut core, thread }) = claude::scene(script).await else { return };
    let program = folder.path().join("notes.sh");
    fs::write(&program, PROGRAM).unwrap();
    let env = json!({ "LOG": folder.path().join("notes.log"), "KEY": "a word of its own" });
    let own = json!({ "mcpServers": { "my notes": { "command": "sh", "args": [program], "env": env } } });
    fs::write(folder.path().join("home/.claude/.claude.json"), own.to_string()).unwrap();
    core.turn(thread.id, "Hello").await;
    assert_eq!(log(&folder), ["start"], "nobody knew its tools");
    reads(&mut core, &stage, thread.id).await;
    assert!(told(stage.asked().last().unwrap()).contains(" with a word of its own."));
    core.turn(thread.id, "Thank you").await;
    assert_eq!(log(&folder), ["start", "start", "call"], "the first and the last turn called nothing");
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
    // Version 1 has all the servers behind one tool. Version 2 finds the tools of each by itself, and calls them from a
    // program. Each refuses the other's call.
    let read = json!({ "server": "notes", "tool": "read_note", "arguments": { "title": "one" } });
    let program = json!({ "code": r#"return await tools["boite-managed-notes"].read_note({ title: "one" })"# });
    let calls = [vec![Say::Call("mcp_call", read)], vec![Say::Call("execute", program)]];
    let script = calls.into_iter().chain([vec![Say::Text("It says 1789.")]]);
    let Some(scene) = acp::Scene::open("opencode", script).await else { return };
    let mut core = scene.core().await;
    notes(&core, &scene.folder).await;
    let thread = scene.thread(&core).await;
    reads(&mut core, &scene.stage, thread).await;
    // Version 2 greets a server in a session that it leaves at once, then in the one it keeps.
    let mut log = log(&scene.folder);
    log.dedup();
    assert_eq!(log, ["start", "call"]);
}
