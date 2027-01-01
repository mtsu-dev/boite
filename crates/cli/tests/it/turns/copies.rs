//! A conversation that is compacted while it goes on: it takes a copy that its agent compacted meanwhile.

use super::turns;
use crate::{
    core::{Core, Folder, holds, soon},
    team::{alone, spawn},
};
use api::{
    ThreadId,
    messages::{Message, Part, Role, Trigger},
    threads::Archive,
    turns::{Operation, Turn},
};
use serde_json::{Value, json};

async fn begin(folder: &Folder, more: &[(&str, &str)]) -> (Core, ThreadId) {
    let core = Core::start_with(folder, more.iter().map(|(name, value)| (*name, value.to_string()))).await;
    let rule = json!({ "autoCompact": { "tokens": 80_000, "moments": [] }, "backgroundCompaction": true });
    core.set(rule).await;
    let thread = core.thread(folder).await.id;
    (core, thread)
}

/// Waits until it goes on in another session, and gives what that one is called.
async fn moved(core: &Core, thread: ThreadId, generation: u64) -> String {
    soon("it goes on in a copy", async || core.row(thread).await.session_generation == generation).await;
    core.row(thread).await.session_id.unwrap()
}

/// What tells of a compaction in a conversation: how full it was, and whether nothing waited for that.
async fn told(core: &Core, thread: ThreadId) -> Vec<(Role, Option<u64>, Option<bool>)> {
    let of = |message: Message| {
        let role = message.head.role;
        message.parts.into_iter().filter_map(move |part| match part.read().unwrap() {
            Part::Compaction { trigger: Trigger::Auto, pre_tokens, background, .. } => {
                Some((role, pre_tokens, background))
            }
            _ => None,
        })
    };
    core.messages(thread).await.into_iter().flat_map(of).collect()
}

fn is_compaction(turn: &Turn) -> bool {
    turn.execution.operation == Some(Operation::Compact)
}

#[tokio::test]
async fn a_copy_compacted_meanwhile_takes_the_place_of_a_full_conversation() {
    let folder = Folder::new();
    let (mut core, thread) = begin(&folder, &[]).await;
    core.turn(thread, "/context 70000\nblue widgets").await;
    let before = core.row(thread).await;
    core.turn(thread, "/context 90000\nred ones\n/say Noted.").await;
    let name = moved(&core, thread, before.session_generation + 1).await;
    assert_eq!(name, format!("{}~turn-1", before.session_id.unwrap()), "the copy of the turn that came near the limit");
    assert_eq!(core.row(thread).await.context.unwrap().tokens, 300);
    assert_eq!(told(&core, thread).await, [(Role::System, Some(90_000), Some(true))]);

    let next = core.answer(thread, "go on").await;
    holds(&next, &["Your context was compacted ahead of time", "User: ", "red ones", "Noted.", "request:\ngo on"]);
    assert!(!next.contains("blue widgets"), "that is in the summary: {next}");
    assert_eq!(core.answer(thread, "once more").await, "once more", "it is told once");
    assert!(!turns(&core, thread).await.iter().any(is_compaction), "nothing waited for it");
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_that_is_full_at_once_waits_for_its_copy() {
    let folder = Folder::new();
    let (mut core, thread) = begin(&folder, &[]).await;
    core.turn(thread, "/context 90000\nall of it").await;
    let generation = core.row(thread).await.session_generation;
    moved(&core, thread, generation + 1).await;
    assert_eq!(core.answer(thread, "go on").await, "go on", "nothing was said since");
    assert!(!turns(&core, thread).await.iter().any(is_compaction));
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_whose_copies_fail_is_compacted_in_a_turn() {
    let folder = Folder::new();
    let (mut core, thread) = begin(&folder, &[("BOITE_ECHO_KEEPS", "1")]).await;
    core.turn(thread, "/context 90000\nall of it").await;
    soon("it is compacted in a turn", async || turns(&core, thread).await.iter().any(is_compaction)).await;
    soon("that is over", async || core.row(thread).await.context.is_some_and(|context| context.tokens == 300)).await;
    let (row, told) = (core.row(thread).await, told(&core, thread).await);
    assert!(!row.session_id.unwrap().contains('~') && told.iter().all(|(.., background)| background.is_none()));
    core.stop().await;
    let log = std::fs::read_to_string(folder.data().join("logs/core.ndjson")).unwrap();
    assert_eq!(log.matches("Background compaction dropped: It keeps all of it.").count(), 2, "{log}");
}

#[tokio::test]
async fn a_copy_begins_late_and_its_log_says_what_became_of_it() {
    let folder = Folder::new();
    let (mut core, thread) = begin(&folder, &[]).await;
    let other = core.thread(&folder).await.id;
    core.turn(thread, "/context 66000\nblue widgets").await;
    core.turn(thread, "/context 70000\nsome more").await;
    let before = core.row(thread).await;
    core.turn(thread, "/context 90000\nred ones").await;
    moved(&core, thread, before.session_generation + 1).await;
    core.turn(other, "/context 70000\nnobody goes on here").await;
    let log = || std::fs::read_to_string(folder.data().join("logs/core.ndjson")).unwrap();
    soon("both copies are made", async || log().matches("background-compaction.made").count() == 2).await;
    core.stop().await;

    let log = log();
    let lines = log.lines().filter(|line| !line.is_empty());
    let all = lines.map(|line| serde_json::from_str::<Value>(line).unwrap());
    let all = all.filter_map(|line| {
        let event = line["event"].as_str()?.strip_prefix("background-compaction.")?.to_string();
        Some((event, line["threadId"] == json!(thread), line["data"].clone()))
    });
    let all = all.collect::<Vec<_>>();
    let of = |name: &str, is_first: bool| {
        let mut them = all.iter().filter(|(event, first, _)| event == name && *first == is_first);
        let one = them.next().unwrap_or_else(|| panic!("no {name} in {all:?}")).2.clone();
        assert!(them.next().is_none(), "{name} is said once: {all:?}");
        one
    };
    for is_first in [true, false] {
        let made = of("made", is_first);
        assert_eq!((&made["from"], &made["after"]), (&json!(70_000), &json!(300)), "at 66000 of 80000 it is too early");
    }
    assert_eq!(of("taken", true)["from"], json!(70_000));
    let unused = of("unused", false);
    assert_eq!((&unused["reason"], &unused["made"]), (&json!("the core ended"), &json!(true)));
    assert_eq!(all.len(), 4, "{all:?}");
}

#[tokio::test]
async fn a_child_that_is_put_away_leaves_no_copy() {
    let folder = Folder::new();
    let core = alone(&folder).await;
    core.set(json!({ "autoCompact": { "tokens": 80_000, "moments": [] }, "backgroundCompaction": true })).await;
    let parent = core.thread(&folder).await.id;
    // Near the limit and not at it: nothing but its end has the copy go.
    let child = spawn(&core, parent, "/context 70000\nall done").await;
    soon("its parent has its result", async || core.row(child).await.archived).await;
    let log = || std::fs::read_to_string(folder.data().join("logs/core.ndjson")).unwrap();
    soon("its copy goes with it", async || log().contains("went unused: its work is done")).await;
    core.stop().await;
    assert_eq!(log().matches("background-compaction.unused").count(), 1, "it is said once");
}

#[tokio::test]
async fn a_conversation_that_is_archived_leaves_no_copy() {
    let folder = Folder::new();
    let (mut core, thread) = begin(&folder, &[]).await;
    core.turn(thread, "/context 70000\nthat is all").await;
    let log = || std::fs::read_to_string(folder.data().join("logs/core.ndjson")).unwrap();
    soon("a copy is made", async || log().contains("background-compaction.made")).await;
    core.ask::<Archive>(json!({ "threadId": thread })).await;
    soon("its copy goes with it", async || log().contains("went unused: the conversation was put away")).await;
    core.stop().await;
}
