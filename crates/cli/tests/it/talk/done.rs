//! When an agent may not put its own conversation away.

use super::said;
use crate::{
    core::{Folder, commands, holds},
    mochis::{born, count},
    team::alone,
};
use api::{devices::Focus, settings, threads::Archive};
use serde_json::json;

/// Whoever writes something does not have the conversation go away under their hands.
#[tokio::test]
async fn a_conversation_stays_as_long_as_something_is_written_there() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let thread = core.thread(&folder).await.id;
    let own = json!({ "threadId": thread, "protectedThreadIds": [thread] });
    let any = json!({ "threadId": thread, "protectAllThreads": true });
    for written in [own, any] {
        core.ask::<Focus>(written).await;
        said(&mut core, thread, &commands(["thread done --now"])).await;
        let note = core.last_words(thread).await;
        holds(&note, &["it stays open: the user has unsent input open on a device"]);
        assert!(!core.row(thread).await.archived);
    }
    core.ask::<Focus>(json!({ "threadId": thread })).await;
    said(&mut core, thread, &commands(["thread done --now"])).await;
    assert!(core.row(thread).await.archived);
    core.stop().await;
}

/// Old ones are deleted by themselves, and nobody looks on. That of a mochi goes with the mochi alone.
#[tokio::test]
async fn an_old_one_is_not_deleted_while_something_is_written_there() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (_, mochi) = born(&mut core, &folder, "Pixel").await;
    let thread = core.thread(&folder).await.id;
    core.ask::<Focus>(json!({ "protectedThreadIds": [thread] })).await;
    core.ask::<Archive>(json!({ "threadId": thread, "onlyIfIdle": true })).await;
    let old = "UPDATE threads SET data = json_set(data, '$.doneAt', 1000) WHERE id IN (?1, ?2)";
    assert_eq!(folder.journal().execute(old, [thread, mochi].map(|id| id.to_string())), Ok(2));
    for (days, left) in [(29, vec![mochi, thread]), (28, vec![mochi])] {
        core.ask::<settings::Set>(json!({ "threadDoneRetentionDays": days })).await;
        for id in [thread, mochi] {
            let is_there = count(&folder, &format!("SELECT count(*) FROM threads WHERE id = '{id}'")) == 1;
            assert_eq!(is_there, left.contains(&id), "after {days} days");
        }
        core.ask::<Focus>(json!({})).await;
    }
    core.stop().await;
}

/// It is where its person finds it, and where what happens around it is told.
#[tokio::test]
async fn that_of_a_mochi_stays() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (_, thread) = born(&mut core, &folder, "Pixel").await;
    let told = said(&mut core, thread, &commands(["thread done --now"])).await;
    holds(&told, &["a mochi's thread stays open"]);
    assert!(!core.row(thread).await.archived);
    core.stop().await;
}
