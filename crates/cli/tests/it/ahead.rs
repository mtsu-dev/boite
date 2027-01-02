//! The agent of a conversation that somebody has on a screen, before they ask it something.

use crate::{
    claude,
    codex::Set,
    core::{Core, Folder, git, repository, slow_checkout, soon},
    stage::Say,
    turns::pipes,
    workspace::{add_project, converse},
};
use api::{
    ThreadId,
    devices::{Focus, FocusParams},
    threads::Archive,
    turns::{self, TurnStatus},
};
use serde_json::{Value, json};
use std::{fs, path::Path, time::Duration};
use tokio::time::sleep;

fn shown(thread_id: Option<ThreadId>, is_writing: bool) -> FocusParams {
    let protected_thread_ids = thread_id.filter(|_| is_writing).iter().map(ToString::to_string).collect();
    FocusParams { thread_id, attentive: true, protected_thread_ids, ..FocusParams::default() }
}

/// Shows a conversation, or none.
pub async fn look(core: &Core, thread_id: Option<ThreadId>, is_writing: bool) {
    core.call::<Focus>(shown(thread_id, is_writing)).await;
}

/// The process of the agent this conversation has at work, if it has one.
fn at_work(folder: &Folder, thread: ThreadId) -> Option<Value> {
    let sql = "SELECT max(data) FROM runs WHERE id = ?1";
    let run: Option<String> = folder.journal().query_row(sql, [thread.to_string()], |row| row.get(0)).unwrap();
    run.map(|run| serde_json::from_str::<Value>(&run).unwrap()["child"].clone())
}

/// A conversation has no agent any more, and gets none by itself.
pub async fn none(folder: &Folder, thread: ThreadId) {
    soon("it left", async || at_work(folder, thread).is_none()).await;
    sleep(Duration::from_millis(500)).await;
    assert_eq!(at_work(folder, thread), None, "another one came after it");
}

pub async fn ready(folder: &Folder, thread: ThreadId) -> Value {
    soon("an agent is ready", async || at_work(folder, thread).is_some()).await;
    folder.agent()
}

#[tokio::test]
async fn an_agent_is_ready_before_the_first_prompt_and_takes_it() {
    let Some(set) = Set::open([vec![Say::Text("At once.")], vec![Say::Text("Again.")]]).await else { return };
    let mut core = set.core().await;
    let thread = core.thread_with(&set.folder, "codex").await.id;
    let other = core.thread_with(&set.folder, "codex").await.id;

    // Whoever only goes by starts nothing.
    look(&core, Some(other), false).await;
    look(&core, Some(thread), true).await;
    let process = ready(&set.folder, thread).await;
    assert_eq!(at_work(&set.folder, other), None);

    // Nobody can tell from the conversation, and the model was asked nothing.
    assert_eq!(core.row(thread).await.session_id, None);
    assert!(core.messages(thread).await.is_empty() && set.stage.asked().is_empty());

    assert_eq!(core.answer(thread, "hello").await, "At once.");
    assert_eq!(set.folder.agent(), process, "the one that was ready has it");
    let session = core.row(thread).await.session_id;
    assert!(session.is_some());

    // The next core makes the same conversation ready again.
    core.stop().await;
    let mut core = set.core().await;
    core.subscribe(thread).await;
    look(&core, Some(thread), false).await;
    let next = ready(&set.folder, thread).await;
    assert_ne!(next, process);
    assert_eq!(core.answer(thread, "and now?").await, "Again.");
    assert_eq!((set.folder.agent(), core.row(thread).await.session_id), (next, session));
    assert!(set.stage.heard().contains("At once."));
    core.stop().await;
}

#[tokio::test]
async fn an_agent_that_is_ready_follows_what_is_chosen() {
    let Some(mut scene) = claude::scene([vec![Say::Text("Careful.")]]).await else { return };
    scene.core.keep_agents().await;
    let thread = scene.thread.id;
    look(&scene.core, Some(thread), true).await;
    let first = ready(&scene.folder, thread).await;

    // Claude Code can be told of a model, and not to go back to its own.
    let other = scene.core.other_model(&scene.thread).await;
    scene.core.change(thread, json!({ "model": other })).await;
    let runs_on = "SELECT coalesce(data -> 'session' ->> 'model', '') FROM runs";
    let model = || scene.folder.journal().query_row(runs_on, (), |row| row.get::<_, String>(0)).unwrap();
    soon("it is told of the model", async || model() == other).await;
    scene.core.change(thread, json!({ "model": null })).await;
    let is_another = async || at_work(&scene.folder, thread).is_some_and(|now| now != first);
    soon("another one is ready", is_another).await;
    let second = scene.folder.agent();
    scene.core.change(thread, json!({ "effort": "high" })).await;
    assert_eq!(scene.core.answer(thread, "go").await, "Careful.");
    assert_eq!(scene.folder.agent(), second, "it was told of the effort");

    // One that is put away needs none.
    scene.core.ask::<Archive>(json!({ "threadId": thread })).await;
    soon("it left", async || at_work(&scene.folder, thread).is_none()).await;
    scene.core.stop().await;
}

#[tokio::test]
async fn an_agent_that_only_repeats_is_not_made_ready() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    look(&core, Some(thread), true).await;
    assert_eq!(at_work(&folder, thread), None);
    core.turn(thread, "hello").await;
    look(&core, None, false).await;
    core.stop().await;
}

#[tokio::test]
async fn another_agent_is_ready_after_a_stop_for_whoever_writes() {
    let script = [vec![Say::Text("One"), Say::Hold], vec![Say::Text("Two"), Say::Hold], vec![Say::Text("Three.")]];
    let Some(mut scene) = claude::scene(script).await else { return };
    let thread = scene.thread.id;

    // What was typed before the stop is still there, and no screen says so again.
    look(&scene.core, Some(thread), true).await;
    let first = ready(&scene.folder, thread).await;
    let turn = scene.core.prompt(thread, "one").await;
    scene.core.writes().await;
    scene.core.stop_turn(&turn).await;
    let is_another = async || at_work(&scene.folder, thread).is_some_and(|now| now != first);
    soon("another one is ready", is_another).await;

    // Whoever only reads what was said has none, until they write.
    look(&scene.core, Some(thread), false).await;
    let turn = scene.core.prompt(thread, "two").await;
    scene.core.writes().await;
    // Nor because of what they chose meanwhile, which the next prompt finds.
    scene.core.change(thread, json!({ "effort": "high" })).await;
    scene.core.stop_turn(&turn).await;
    none(&scene.folder, thread).await;
    look(&scene.core, Some(thread), true).await;
    let last = ready(&scene.folder, thread).await;
    assert_eq!(scene.core.answer(thread, "three").await, "Three.");
    assert_eq!(scene.folder.agent(), last, "the one that was ready has it");
    scene.core.stop().await;
}

/// It never hears that it has to go.
#[tokio::test]
async fn another_agent_is_ready_after_one_that_dies_of_the_stop() {
    let folder = Folder::new();
    pipes::install(&folder, "acp");
    let mut core = Core::start(&folder).await;
    core.keep_agents().await;
    let thread = core.thread_with(&folder, "piper").await.id;
    look(&core, Some(thread), true).await;
    let first = ready(&folder, thread).await;
    let turn = core.prompt(thread, "This one says nothing.").await;
    let works = "SELECT count(*) FROM runs WHERE data ->> 'turn' = ?1";
    let has_it = || folder.journal().query_row(works, [turn.id.to_string()], |row| row.get::<_, i64>(0)).unwrap();
    soon("it has its prompt", async || has_it() == 1).await;
    core.stop_turn(&turn).await;
    let is_another = async || at_work(&folder, thread).is_some_and(|now| now != first);
    soon("another one is ready", is_another).await;
    core.stop().await;
}

/// On Windows it would sit in there like a git that puts the rest of the files, which a prompt waits for.
#[tokio::test]
async fn an_agent_is_not_made_ready_in_half_a_worktree() {
    let folder = Folder::new();
    let path = repository(&folder);
    pipes::install(&folder, "acp");
    let core = Core::start(&folder).await;
    core.keep_agents().await;
    let project = add_project(&core, &path).await;
    let piper = json!({ "providerId": "piper", "accountId": core.account("piper").await.unwrap().id });
    let whole = converse(&core, &project, piper.clone()).await.unwrap().id;
    let mut own = piper;
    own["worktree"] = json!({ "branch": "mine" });
    let half = converse(&core, &project, own).await.unwrap();
    git(&path, &["worktree", "remove", &half.cwd]);
    let begun = slow_checkout(&path, 20);
    let client = core.client.clone();
    let asked = serde_json::from_value(json!({ "threadId": half.id, "prompt": "hello" })).unwrap();
    let asking = host::task::spawn(async move { client.call::<turns::Start>(&asked).await.map(drop) });
    soon("its folder comes back", async || begun.exists()).await;
    core.hand_over().await;
    assert!(asking.await.unwrap().is_err());

    let mut core = Core::start(&folder).await;
    look(&core, Some(half.id), true).await;
    let (other, _events) = core.another().await;
    other.call::<Focus>(&shown(Some(whole), true)).await.unwrap();
    ready(&folder, whole).await;
    let link = fs::read_to_string(Path::new(&half.cwd).join(".git"));
    let known = || git(&path, &["worktree", "list", "--porcelain"]);
    assert_eq!(at_work(&folder, half.id), None, "{link:?}, {}", known());
    core.subscribe(half.id).await;
    assert_eq!(core.turn(half.id, "hello again").await.status, TurnStatus::Done);
    assert_eq!(git(Path::new(&half.cwd), &["status", "--porcelain"]), "", "all its files are there");
    core.stop().await;
}
