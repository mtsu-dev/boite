//! A conversation that Claude Code compacts a copy of while it goes on.

use super::{Scene, scene, told};
use crate::{
    core::soon,
    stage::{Line, Say},
    titles,
};
use api::{
    messages::{Part, Role},
    turns::TurnStatus,
};
use serde_json::json;
use std::fs;

async fn begin(script: impl IntoIterator<Item = Line>) -> Option<Scene> {
    let scene = scene(script).await?;
    let rule = json!({ "autoCompact": { "tokens": 80_000, "moments": [] }, "backgroundCompaction": true });
    scene.core.set(rule).await;
    Some(scene)
}

#[tokio::test]
async fn it_goes_on_in_a_copy_that_has_what_was_said_since() {
    let script = [
        vec![Say::Fills(70_000), Say::Text("The first answer.")],
        vec![Say::Text("<summary>They asked for a first thing.</summary>")],
        vec![Say::Fills(76_000), Say::Text("The second answer.")],
        vec![Say::Text("The third answer.")],
    ];
    let Some(mut scene) = begin(script).await else { return };
    let thread = scene.thread.id;
    assert_eq!(scene.said("First").await.status, TurnStatus::Done);
    let before = scene.core.row(thread).await;
    soon("a copy is compacted", async || scene.stage.asked().len() == 2).await;
    assert_eq!(scene.said("Second").await.status, TurnStatus::Done);
    // Another turn like that one would reach the limit.
    soon("it goes on in the copy", async || {
        scene.core.row(thread).await.session_generation == before.session_generation + 1
    })
    .await;
    assert_ne!(scene.core.row(thread).await.session_id, before.session_id);
    let last = scene.core.messages(thread).await.pop().unwrap();
    assert_eq!(last.head.role, Role::System);
    let parts = scene.parts().await;
    let [Part::Compaction { background: Some(true), pre_tokens: Some(76_200), .. }] = parts[..] else {
        panic!("{parts:?}")
    };

    assert_eq!(scene.said("Third").await.status, TurnStatus::Done);
    let asked = scene.stage.asked();
    let heard = told(asked.last().unwrap());
    let knows = ["They asked for a first thing.", "Second", "The second answer.", "Third"];
    assert!(knows.iter().all(|known| heard.contains(known)), "{heard}");
    let not = ["The first answer.", "Your context was compacted ahead of time"];
    assert!(!not.iter().any(|not| heard.contains(not)), "its file has what was said since: {heard}");
    assert_eq!(asked.len(), 4, "no turn was made for it");
    scene.core.stop().await;
}

#[tokio::test]
async fn a_copy_that_nobody_took_goes_with_its_core() {
    let script = [
        vec![Say::Fills(70_000), Say::Text("The first answer.")],
        vec![Say::Text("<summary>They asked for a first thing.</summary>")],
    ];
    let Some(mut scene) = begin(script).await else { return };
    scene.said("First").await;
    let own = scene.core.row(scene.thread.id).await.session_id.unwrap();
    let all = scene.folder.path().join("home/.claude/projects");
    let has_summary = |file| fs::read_to_string(file).unwrap().contains("They asked for a first thing.");
    soon("a copy is compacted", async || titles::files(&all, "jsonl").into_iter().any(has_summary)).await;
    scene.core.stop().await;
    let left = titles::files(&all, "jsonl");
    assert!(matches!(&left[..], [left] if left.ends_with(format!("{own}.jsonl"))), "{left:?}");
}
