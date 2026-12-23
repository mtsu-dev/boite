//! Codex makes room in a conversation that is long.

use super::{Set, free_thread};
use crate::{core::soon, stage::Say};
use api::{threads, turns};
use serde_json::json;

/// Codex takes nothing while it makes room, so the app keeps it for the next turn.
#[tokio::test]
async fn what_is_said_while_codex_makes_room_is_the_next_turn() {
    let script = [vec![Say::Text("Fine.")], vec![Say::Text("Hurried.")]];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = free_thread(&core, &set.folder).await;
    core.turn(thread.id, "go").await;
    let compact = threads::CompactParams { thread_id: thread.id, expected_selection_version: None };
    let turn = core.call::<threads::Compact>(compact).await;
    let more = json!({ "threadId": thread.id, "turnId": turn.id, "prompt": "hurry", "clientRequestId": "hurry-up" });
    assert!(!core.ask::<turns::Steer>(more).await.accepted);
    core.done(turn.id).await;
    assert_eq!(core.answer(thread.id, "hurry").await, "Hurried.");
    assert!(set.stage.heard().contains("hurry"), "{}", set.stage.heard());
    core.stop().await;
}

#[tokio::test]
async fn codex_makes_room_in_a_copy_when_nobody_waits() {
    let Some(set) = Set::open([vec![Say::Text("Fine.")], vec![Say::Text("Went on.")]]).await else { return };
    let mut core = set.core().await;
    let rule = json!({ "tokens": null, "moments": ["turn-end"] });
    core.set(json!({ "autoCompact": rule, "backgroundCompaction": true })).await;
    let thread = core.thread_with(&set.folder, "codex").await.id;
    core.turn(thread, "go").await;
    let before = core.row(thread).await.session_id;
    soon("it goes on in the copy", async || core.row(thread).await.session_id != before).await;
    assert_eq!(core.answer(thread, "go on").await, "Went on.");
    // The model of the test sums everything up in one word.
    let told = set.stage.asked()[1].to_string();
    assert!(told.contains("aside") && !told.contains("Fine."), "{told}");
    let turns = core.open(thread).await["turns"].take();
    assert!(turns.as_array().unwrap().iter().all(|turn| turn["execution"]["operation"].is_null()), "{turns}");
    core.stop().await;
}
