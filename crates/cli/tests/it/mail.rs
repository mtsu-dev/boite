//! What a team writes to each other: how many letters at once, what becomes of one, and which of them wake somebody.

use crate::{
    core::{Core, Folder, commands, soon, words},
    internet::Internet,
    mochis::born,
    pulls::{GitHub, pull, url},
    talk::stranger,
    team::{alone, only_echo, spawn, spawn_with},
    updates::{busy_with_an_update, start},
};
use api::{
    Empty, ThreadId,
    letters::{Letter, LetterStatus},
    messages::Role,
    permissions::Requested,
    projects,
    pulls::Unwatch,
    scheduler, settings, talk,
    team::{self, Team},
    turns::{self, Finished, Operation},
};
use serde_json::{Value, json};
use std::fs;

/// How a conversation is to be reached from now on.
fn ways(thread: ThreadId, mode: &str, paused: bool) -> Value {
    json!({ "threadId": thread, "config": { "mode": mode, "resources": "", "remote": true, "paused": paused } })
}

async fn letters(core: &Core, parent: ThreadId) -> Vec<Letter> {
    let Team { messages, .. } = core.ask::<team::Get>(json!({ "threadId": parent })).await;
    messages
}

/// The letters that a conversation has read, as its agent was given them: a batch a time.
async fn batches(core: &Core, thread: ThreadId) -> Vec<Vec<Value>> {
    let read = |text: String| serde_json::from_str(text.lines().last()?).ok();
    let messages = core.messages(thread).await;
    let told = messages.iter().filter(|message| message.head.role == Role::System);
    told.filter_map(|message| read(words(&message.parts))).collect()
}

#[tokio::test]
async fn letters_that_wait_together_are_read_four_at_a_time_in_their_order() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let child = spawn(&core, parent, "/alone\n/allow rest").await;
    let asked = core.hear::<Requested>(|_| true).await.0;
    let said = ["one", "two", "three", "four", "five", "six"];
    let mut last = None;
    for text in said {
        let params = json!({ "threadId": parent, "toThreadId": child, "text": text, "requestId": text });
        last = Some(core.ask::<team::Send>(params).await);
    }
    let last = json!(last.unwrap());
    assert_eq!((&last["status"], &last["to"]["threadId"]), (&json!("received"), &json!(child)));
    assert_eq!((&last["from"]["project"], &last["toProject"]), (&json!("project"), &json!("project")));
    core.allow(asked.id).await;
    soon("all are read", async || batches(&core, child).await.len() == 2).await;
    let texts: Vec<Vec<_>> = batches(&core, child).await.iter().map(|batch| batch.iter().map(text).collect()).collect();
    assert_eq!(texts, [&said[..4], &said[4..]]);
}

fn text(letter: &Value) -> String {
    letter["text"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn a_letter_whose_turn_failed_is_not_told_again() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let child = spawn(&core, parent, "/allow rest\nthe port is 8080").await;
    let asked = core.hear::<Requested>(|_| true).await.0;
    core.turn(parent, "go on\n/fail out of credit").await;
    core.allow(asked.id).await;
    core.hear::<Finished>(|event| event.0.thread_id == child).await;
    core.turn(parent, "go on\n/fail still out of credit").await;
    let unsure = letters(&core, parent).await.remove(0);
    assert_eq!(unsure.status, LetterStatus::Uncertain, "its agent may have read it");
    assert!(unsure.error.is_some());

    core.turn(parent, "try again").await;
    assert_eq!(batches(&core, parent).await.len(), 1, "told once");
    assert_eq!(letters(&core, parent).await[0].status, LetterStatus::Uncertain);
}

#[tokio::test]
async fn what_a_child_says_of_its_pull_request_wakes_its_parent_once_nobody_watches_it() {
    let folder = Folder::new();
    let github = GitHub::new(&folder);
    github.show(&pull(1, json!({})));
    let mut core = github.core(&folder).await;
    only_echo(&core).await;
    let parent = core.thread(&folder).await.id;
    let child = spawn(&core, parent, &commands([format!("pr link {}", url(1)), "pr watch".into()])).await;
    core.hear::<Finished>(|event| event.0.thread_id == parent).await;
    assert_eq!(core.row(child).await.pull_request_watches.len(), 1);
    assert!(!core.row(child).await.archived, "it still has something to do");
    core.stop().await;

    github.show(&pull(1, json!({ "mergeable": "CONFLICTING" })));
    folder.journal().execute("UPDATE timers SET at = 0", []).unwrap();
    let mut core = github.core(&folder).await;
    core.subscribe(parent).await;
    soon("an answer about the pull request", async || letters(&core, parent).await.len() == 2).await;
    let about = letters(&core, parent).await.into_iter().find(|letter| letter.quiet == Some(true)).unwrap();
    assert_eq!(about.status, LetterStatus::Delivered);
    assert!(about.text.contains("conflicts with main"), "{}", about.text);
    assert_eq!(batches(&core, parent).await.len(), 1, "it is there to read, and wakes nobody");

    // Nothing else will wake the child, so what it said last is its result.
    core.ask::<Unwatch>(json!({ "threadId": child, "url": url(1) })).await;
    let turn = core.hear::<Finished>(|event| event.0.thread_id == parent).await.0;
    assert_eq!(turn.execution.operation, Some(Operation::Delegation));
    let told = batches(&core, parent).await;
    assert_eq!(told.len(), 2);
    assert!(text(&told[1][0]).contains("conflicts with main"));
}

#[tokio::test]
async fn only_a_mochi_has_children_in_other_projects() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let other = folder.path().join("other");
    fs::create_dir(&other).unwrap();
    let project = core.ask::<projects::Add>(json!({ "path": other })).await;
    let parent = core.thread(&folder).await.id;
    let there = json!({ "threadId": parent, "task": "look", "requestId": "look", "project": project.id });
    let why = core.refused::<team::Spawn>(there).await.message;
    assert!(why.ends_with("ordinary conversations delegate only in their own project"), "{why}");

    let (_, mochi) = born(&mut core, &folder, "Pixel").await;
    let child = spawn_with(&core, mochi, "look around", json!({ "project": project.id })).await;
    let row = core.row(child).await;
    assert_eq!((row.project_id, row.cwd), (Some(project.id), project.path.clone()));
    let turn = core.hear::<Finished>(|event| event.0.thread_id == mochi).await.0;
    assert_eq!(turn.execution.operation, Some(Operation::Delegation), "and hears of them like anybody");
    let letter = letters(&core, mochi).await.remove(0);
    assert_eq!(letter.from.project.as_deref(), Some("other"));

    core.ask::<projects::Archive>(json!({ "projectId": project.id, "archived": true })).await;
    let gone = json!({ "threadId": mochi, "task": "again", "requestId": "again", "project": project.id });
    let why = core.refused::<team::Spawn>(gone).await.message;
    assert!(why.ends_with("is unavailable to this mochi"), "{why}");
}

#[tokio::test]
async fn letters_wait_again_when_the_turn_they_were_for_never_begins() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let mut core = busy_with_an_update(&folder, &internet).await;
    let writer = core.thread(&folder).await.id;
    let reader = core.thread_with(&folder, "theirs").await.id;
    core.turn(writer, &commands([format!("send {reader} one"), format!("send {reader} two")])).await;
    let states = async |core: &Core| -> Vec<(LetterStatus, Option<String>)> {
        let seen = core.ask::<talk::Get>(json!({ "threadId": reader })).await.messages;
        seen.into_iter().map(|seen| (seen.letter.status, seen.letter.error)).collect()
    };
    let queued = async |core: &Core| core.call::<scheduler::Get>(Empty {}).await.queued.len();
    let about_to = (LetterStatus::Uncertain, Some("Queued for provider delivery".to_string()));
    let waits = (LetterStatus::Received, None);
    assert!(states(&core).await.contains(&about_to));
    assert_eq!(queued(&core).await, 1);

    // Its owner stops it.
    core.ask::<turns::Stop>(json!({ "threadId": reader })).await;
    assert_eq!((states(&core).await, queued(&core).await), (vec![waits.clone(); 2], 0));
    // They let it go on, and pause it.
    core.ask::<talk::Configure>(ways(reader, "brief", false)).await;
    assert_eq!((states(&core).await, queued(&core).await), (vec![about_to.clone(); 2], 1));
    core.ask::<talk::Configure>(ways(reader, "brief", true)).await;
    assert_eq!((states(&core).await, queued(&core).await), (vec![waits; 2], 0));
    core.ask::<talk::Configure>(ways(reader, "brief", false)).await;
    core.crash().await;

    // Whoever wrote may do so no longer.
    let core = start(&folder, &internet).await;
    assert_eq!(queued(&core).await, 1, "a crash changes nothing of it");
    core.ask::<talk::Configure>(ways(writer, "off", false)).await;
    let off = (LetterStatus::Rejected, Some("Coordination disabled".to_string()));
    assert_eq!((states(&core).await, queued(&core).await), (vec![off; 2], 0));
    fs::write(folder.path().join("go"), "").unwrap();
    let said = core.messages(reader).await;
    assert!(said.iter().all(|message| message.head.role == Role::System), "its agent never spoke: {said:?}");
}

#[tokio::test]
async fn a_letter_brings_back_the_project_of_its_reader_once_it_is_read() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (writer, reader) = (core.thread(&folder).await.id, stranger(&core, &folder).await);
    let project = core.row(reader).await.project_id.unwrap();
    core.ask::<settings::Set>(json!({ "coordinationReach": "machine" })).await;
    core.ask::<talk::Configure>(ways(reader, "brief", true)).await;
    core.ask::<projects::Archive>(json!({ "projectId": project, "archived": true })).await;
    let is_away = async |core: &Core| {
        let all = core.call::<projects::List>(Empty {}).await;
        all.into_iter().find(|one| one.id == project).unwrap().archived == Some(true)
    };
    core.turn(writer, &commands([format!("send {reader} hello")])).await;
    assert!(is_away(&core).await, "nobody works in it yet");
    core.ask::<talk::Configure>(ways(reader, "brief", false)).await;
    core.hear::<Finished>(|event| event.0.thread_id == reader).await;
    assert!(!is_away(&core).await);
}
