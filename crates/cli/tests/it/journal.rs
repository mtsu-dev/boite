//! Another program holds the journal, as one that looks into it or copies it may.

use crate::core::{Core, Folder};
use api::{
    code, messages,
    threads::{Get, Update},
    turns::TurnStatus,
};
use serde_json::json;
use std::time::{Duration, Instant};
use tokio::time::sleep_until;

#[tokio::test]
async fn a_turn_outlasts_a_program_that_holds_the_journal() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let words = (0..60).map(|word| format!("w{word}")).collect::<Vec<_>>().join(" ");
    let turn = core.prompt(thread, &format!("/slow 20\n{words}")).await;
    core.hear::<messages::Delta>(|delta| delta.text.contains("w9 ")).await;

    let journal = folder.journal();
    journal.execute_batch("BEGIN IMMEDIATE").unwrap();
    let held = Instant::now();
    // Longer than whoever asks for a change waits, and than what the turn had left to say.
    let lets_go = (held + Duration::from_secs(13)).into();
    let refused = core.refused::<Update>(json!({ "threadId": thread, "title": "Too soon" })).await;
    assert_eq!(refused.code, code::UNAVAILABLE, "{}", refused.message);
    assert!(held.elapsed() < Duration::from_secs(12), "told after {:?}", held.elapsed());
    let asked = Instant::now();
    core.ask::<Get>(json!({ "threadId": thread })).await;
    assert!(asked.elapsed() < Duration::from_secs(1), "what is only read waited {:?}", asked.elapsed());
    sleep_until(lets_go).await;
    journal.execute_batch("ROLLBACK").unwrap();

    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    assert_eq!(core.last_words(thread).await, words, "every word, once");
    assert_eq!(core.change(thread, json!({ "title": "In time" })).await.title, "In time");
    core.stop().await;
}
