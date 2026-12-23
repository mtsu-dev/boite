//! Codex makes room in a conversation that is long.

use super::{Set, free_thread};
use crate::{core::soon, stage::Say};
use api::{composer, threads, turns};
use serde_json::json;

/// Nobody adds to a compaction: a client has it wait, and it is said next.
#[tokio::test]
async fn words_for_a_compaction_are_the_next_turn() {
    let script = [vec![Say::Text("Fine.")], vec![Say::Text("Hurried.")]];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = free_thread(&core, &set.folder).await;
    let turn = core.prompt(thread.id, "go").await;
    core.done(turn.id).await;
    let compact = threads::CompactParams { thread_id: thread.id, expected_selection_version: None };
    let turn = core.call::<threads::Compact>(compact).await;
    let hurry = json!({ "threadId": thread.id, "prompt": "hurry", "clientRequestId": "hurry" });
    let into = api::merge(&hurry.to_string(), &json!({ "turnId": turn.id }).to_string());
    assert!(!core.ask::<turns::Steer>(serde_json::from_str(&into).unwrap()).await.accepted);
    core.ask::<composer::Enqueue>(hurry).await;
    core.done(turn.id).await;
    let next = core.hear::<turns::Started>(|turns::Started(next)| next.id != turn.id).await.0;
    core.done(next.id).await;
    assert_eq!(core.last_words(thread.id).await, "Hurried.");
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
