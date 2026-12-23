//! Codex Computer Use, which acts on the programs of a person. OpenAI signs none for a test, so each brings what stands
//! in for it, and Boite does the same with that on every system.

#[cfg(unix)]
mod mac;
mod windows;

use crate::core::{Core, Folder, holds};
use api::{
    ThreadId,
    desktop::{Backend, ComputerUse, Status, StatusAnswer, computer::Acting},
    threads::ThreadParams,
};
use serde_json::{Value, json};
use std::{fs, path::Path};

/// One gray point.
const PICTURE: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJggg==";

fn lines(file: &Path) -> Vec<String> {
    fs::read_to_string(file).unwrap_or_default().lines().map(String::from).collect()
}

async fn begun(folder: &Folder, env: impl IntoIterator<Item = (&str, String)>) -> (Core, ThreadId) {
    let core = Core::start_with(folder, env).await;
    core.set(json!({ "codexComputerUse": true })).await;
    let thread = core.thread(folder).await.id;
    (core, thread)
}

fn asks(thread: ThreadId, tool: &str, arguments: Value) -> Value {
    json!({ "threadId": thread, "tool": tool, "arguments": arguments })
}

async fn refused(core: &Core, thread: ThreadId, tool: &str, arguments: Value) -> String {
    core.refused::<ComputerUse>(asks(thread, tool, arguments)).await.message
}

async fn status(core: &Core, thread_id: ThreadId) -> StatusAnswer {
    core.call::<Status>(ThreadParams { thread_id }).await
}

async fn acting(core: &Core, thread: ThreadId) -> Option<Acting> {
    status(core, thread).await.computer_use.and_then(|status| status.broker)
}

/// What commands of the agent printed.
async fn ran(core: &mut Core, thread: ThreadId, commands: &[&str]) -> String {
    let commands: Vec<_> = commands.iter().map(|command| format!("/run boite desktop {command}")).collect();
    core.turn(thread, &commands.join("\n")).await;
    core.last_words(thread).await
}

#[tokio::test]
async fn it_acts_only_where_its_owner_wants_it_and_it_is_there() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let StatusAnswer { backend, computer_use, .. } = status(&core, thread).await;
    assert_eq!((backend, computer_use.is_none()), (Backend::AgentDesktop, true));
    let why = refused(&core, thread, "list_apps", json!({})).await;
    assert!(why.starts_with("Codex Computer Use is off"), "{why}");

    core.set(json!({ "codexComputerUse": true })).await;
    let support = status(&core, thread).await.computer_use.unwrap().support;
    assert!(!support.available);
    let missing = support.reason.unwrap();
    let why = refused(&core, thread, "list_apps", json!({})).await;
    assert_eq!(why, format!("no Codex Computer Use on this machine: {missing}"));
    let said = ran(&mut core, thread, &["status", "help"]).await;
    let line = format!("Codex Computer Use unavailable: {missing}");
    holds(&said, &["backend: agent-desktop", &line, "boite desktop <command> [args]   backend: agent-desktop"]);
    core.stop().await;
}
