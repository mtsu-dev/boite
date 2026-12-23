//! A conversation that is compacted while it goes on: it takes a copy that its agent compacted meanwhile.

use super::turns;
use crate::core::{Core, Folder, holds, soon};
use api::{
    ThreadId,
    messages::{Message, Part, Role, Trigger},
    turns::{Operation, Turn},
};
use serde_json::json;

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
