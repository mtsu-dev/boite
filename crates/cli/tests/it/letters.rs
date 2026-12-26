//! What the agent of a conversation is told by others: every letter once, whatever it does and whatever the core does.

use crate::{
    core::{Core, Folder, commands, git, repository, soon, words},
    mochis::born_beside,
    team::{alone, spawn, spawn_with},
};
use api::{
    ThreadId,
    letters::{self, LetterStatus},
    messages::{Role, Started},
    permissions, talk, team,
    threads::{Phase, ProgressChanged},
    turns::{Finished, Operation, Stop, TurnStatus},
};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::time::sleep;

/// What a conversation has read that no person wrote.
async fn read(core: &Core, thread: ThreadId) -> Vec<String> {
    let messages = core.messages(thread).await;
    messages.iter().filter(|message| message.head.role == Role::System).map(|message| words(&message.parts)).collect()
}

#[tokio::test]
async fn children_that_end_together_wake_their_parent_once() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let parent = core.thread(&folder).await.id;
    let slow = spawn(&core, parent, "/allow rest\nthe slow one").await;
    core.subscribe(slow).await;
    let asked = core.hear::<permissions::Requested>(|_| true).await.0;
    let quick = spawn(&core, parent, "the quick one").await;
    core.hear::<Finished>(|event| event.0.thread_id == quick).await;

    let team = core.ask::<team::Get>(json!({ "threadId": parent })).await;
    assert_eq!(json!(team.messages)[0]["status"], "received", "the other one still works");
    assert!(core.messages(parent).await.is_empty());

    core.allow(asked.id).await;
    let turn = core.hear::<Finished>(|event| event.0.thread_id == parent).await.0;
    assert_eq!(turn.execution.operation, Some(Operation::Delegation));
    let read = read(&core, parent).await;
    assert_eq!(read.len(), 1);
    let letters: Vec<Value> = serde_json::from_str(read[0].lines().last().unwrap()).unwrap();
    let expected = [(quick, "the quick one"), (slow, "the slow one")];
    assert_eq!(letters.len(), expected.len());
    for (letter, (child, said)) in letters.iter().zip(expected) {
        assert_eq!((&letter["from"], &letter["origin"]), (&json!(child), &json!("result")));
        let text = letter["text"].as_str().unwrap();
        assert!(text.contains(": done\n") && text.trim_end().ends_with(said), "{text}");
        assert_eq!(letter["relation"], "your subagent");
    }
}

#[tokio::test]
async fn an_agent_that_takes_additions_hears_in_the_middle_of_its_turn() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let parent = core.thread(&folder).await.id;
    let turn = core.prompt(parent, "/hear").await;
    let child = spawn(&core, parent, "it is here").await;
    core.finished(turn.id).await;
    assert_eq!(read(&core, parent).await.len(), 1);
    assert!(core.last_words(parent).await.contains(&child.to_string()));

    // One that does not hears once it is free.
    let turn = core.prompt(parent, "/alone\n/ask ready?").await;
    let question = core.hear::<api::questions::Asked>(|_| true).await.0;
    let child = spawn(&core, parent, "it is there").await;
    core.hear::<team::Changed>(|_| true).await;
    let waits = json!({ "threadId": parent, "agentId": child });
    core.ask::<team::Wait>(waits).await;
    assert_eq!(read(&core, parent).await.len(), 1);
    core.reply(&question, "yes").await;
    core.finished(turn.id).await;
    core.hear::<Finished>(|event| event.0.thread_id == parent).await;
    assert_eq!(read(&core, parent).await.len(), 2);
}

#[tokio::test]
async fn letters_an_agent_gives_back_have_a_turn_of_their_own() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let parent = core.thread(&folder).await.id;
    let turn = core.prompt(parent, "/deaf\n/ask ready?").await;
    let question = core.hear::<api::questions::Asked>(|_| true).await.0;
    let child = spawn(&core, parent, "it is here").await;
    core.hear::<Started>(|event| event.0.head.thread_id == parent && event.0.head.role == Role::System).await;
    // The core does nothing more with it before the turn ends.
    let journal = folder.journal();
    let writes = || journal.query_row("PRAGMA data_version", (), |row| row.get::<_, i64>(0)).unwrap();
    soon("what it gave back waits", async || {
        let before = writes();
        sleep(Duration::from_millis(200)).await;
        writes() == before
    })
    .await;
    core.reply(&question, "yes").await;
    core.finished(turn.id).await;
    let next = core.hear::<Finished>(|event| event.0.thread_id == parent).await.0;
    assert_eq!((next.status, next.execution.operation), (TurnStatus::Done, Some(Operation::Delegation)));
    assert_eq!(read(&core, parent).await.len(), 1);
    assert!(core.last_words(parent).await.contains(&child.to_string()));
}

#[tokio::test]
async fn a_core_that_crashes_before_a_letter_writes_it_when_it_is_back() {
    let folder = Folder::new();
    let path = repository(&folder);
    let mut core = Core::start(&folder).await;
    let parent = core.thread(&folder).await.id;
    let child = spawn_with(&core, parent, "nothing to do", json!({ "worktree": true })).await;
    core.subscribe(child).await;
    // Its worktree is still to be looked at.
    core.hear::<Finished>(|event| event.0.thread_id == child).await;
    core.crash().await;

    let mut core = Core::start(&folder).await;
    core.subscribe(parent).await;
    if read(&core, parent).await.is_empty() || !core.last_words(parent).await.contains("removed with its branch") {
        core.hear::<Finished>(|event| event.0.thread_id == parent).await;
    }
    let read = read(&core, parent).await;
    assert_eq!(read.len(), 1, "{read:?}");
    assert!(read[0].contains("no commit and no change beyond"), "{}", read[0]);
    assert!(!git(&path, &["branch"]).contains("sub-"));
}

#[tokio::test]
async fn a_letter_of_a_mochi_that_is_sent_again_is_the_same_one() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let other = core.thread(&folder).await;
    let (_, mochi) = born_beside(&mut core, &other, "Pixel").await;
    let asked = |request: &str, text: &str| {
        let to = json!({ "coreId": letters::HERE, "threadId": other.id });
        json!({ "threadId": mochi, "to": to, "text": text, "requestId": request })
    };
    let first = core.ask::<talk::Send>(asked("the same one", "Is it dry?")).await;
    assert_eq!(first.origin, letters::Origin::Resident);
    assert_eq!(core.ask::<talk::Send>(asked("the same one", "Is it dry?")).await.id, first.id);
    assert_ne!(core.ask::<talk::Send>(asked("another one", "Is it dry?")).await.id, first.id);
    let why = core.refused::<talk::Send>(asked("the same one", "Is it wet?")).await.message;
    assert!(why.contains("already used for different content"), "{why}");
}

/// One that reads "uncertain" sends its letter again.
#[tokio::test]
async fn a_letter_that_a_free_agent_begins_with_at_once_arrived() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let [writer, other] = [core.thread(&folder).await.id, core.thread(&folder).await.id];
    let child = spawn(&core, writer, "it is here").await;
    core.hear::<Finished>(|event| event.0.thread_id == writer).await;
    let mut stands = vec![];
    for reader in [other, child] {
        let told = crate::talk::said(&mut core, writer, &commands([format!("send {reader} Is it dry?")])).await;
        let said = told.lines().filter(|line| line.starts_with("status: ") || line.starts_with("error: "));
        stands.extend(said.map(String::from));
    }
    assert_eq!(stands, ["status: received"; 2]);
    core.stop().await;
}

/// Whoever did not get the answer asks once more. Only of a turn that was cut can nobody say whether it read them.
#[tokio::test]
async fn a_letter_that_is_sent_again_while_it_is_read_arrived() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let [writer, other] = [core.thread(&folder).await.id, core.thread(&folder).await.id];
    let child = spawn(&core, writer, "it is here").await;
    core.hear::<Finished>(|event| event.0.thread_id == writer).await;
    let text = "Is it dry? [sleep:60000]";
    let to = json!({ "coreId": letters::HERE, "threadId": other });
    let to_other = json!({ "threadId": writer, "to": to, "text": text, "requestId": "other" });
    let to_child = json!({ "threadId": writer, "toThreadId": child, "text": text, "requestId": "child" });
    let sent = async || {
        let other = core.ask::<talk::Send>(to_other.clone()).await.status;
        [other, core.ask::<team::Send>(to_child.clone()).await.status]
    };
    assert_eq!([sent().await, sent().await], [[LetterStatus::Received; 2]; 2]);
    for reader in [other, child] {
        assert!(core.ask::<Stop>(json!({ "threadId": reader })).await.stopped);
    }
    soon("nobody can say whether they were read", async || sent().await == [LetterStatus::Uncertain; 2]).await;
    core.stop().await;
}

/// How the messages of a conversation follow each other: who wrote each, and what.
async fn said(core: &Core, thread: ThreadId) -> Vec<(Role, String)> {
    let messages = core.messages(thread).await;
    messages.iter().map(|message| (message.head.role, words(&message.parts).trim().to_string())).collect()
}

#[tokio::test]
async fn an_answer_goes_on_after_what_came_between() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let one = core.thread(&folder).await.id;
    let other = core.thread(&folder).await.id;
    // What it says is taken in once a frame, and a letter as it comes: one that follows at once would be the first.
    let asked = format!("Before it.\n/pause 100\n/run boite send {other} Hello\n/tool look\nAfter it.");
    let turn = core.prompt(one, &asked).await;
    core.done(turn.id).await;
    let messages = core.messages(one).await;
    let letter = &core.ask::<talk::Get>(json!({ "threadId": one })).await.messages[0];
    let answers: Vec<_> = messages.iter().filter(|message| message.head.role == Role::Assistant).collect();
    assert_eq!(answers.len(), 2, "{messages:?}");
    let sent = letter.letter.created_at;
    assert!(answers[0].head.created_at <= sent && sent <= answers[1].head.created_at);
    assert_eq!(words(&answers[1].parts).trim(), "After it.");

    // The paragraph being written comes to its end where it is. The next one follows what a person added.
    let turn = core.prompt(one, "/slow 400\nIt is so. \n\nAnd so.").await;
    core.hear::<ProgressChanged>(|news| news.progress.turn_id == turn.id && news.progress.phase == Phase::Working)
        .await;
    let before = core.row(one).await.last_user_message_at;
    core.steer(&turn, "Is it?").await;
    assert!(core.row(one).await.last_user_message_at > before, "the lists have it where a person last wrote");
    core.done(turn.id).await;
    let said = said(&core, one).await;
    let expected = [(Role::Assistant, "It is so."), (Role::User, "Is it?"), (Role::Assistant, "And so.Is it?")];
    assert_eq!(said[said.len() - 3..], expected.map(|(role, text)| (role, text.to_string())));
    core.stop().await;
}
