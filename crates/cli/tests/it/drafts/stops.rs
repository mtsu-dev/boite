//! A core that ends while the prompts of a queue leave one after the other.

use super::{keep, key, note, put, queue::item, written};
use crate::core::{Core, Folder, soon, words};
use api::{composer::Section, threads::ThreadStatus};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::time::sleep;

/// Three prompts with a file each, for as many turns: each is said once, in its order, with its file.
async fn is_cut(after: Duration) {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let input = key(Section::Inputs, thread.id);
    let running = core.busy(thread.id).await;
    let mut queued = vec![];
    for (id, effort) in [("One", "low"), ("Two", "high"), ("Three", "low")] {
        let mut next = item(id, id);
        next["attachments"] = json!([keep(&core, note(&format!("The list of {id}"))).await]);
        next["choice"] = json!({ "providerId": "echo", "accountId": thread.account_id, "permissionMode": "default",
            "model": thread.model, "effort": effort });
        queued.push(next);
    }
    put(&core.client, &input, 0, written("Not yet", Value::from(queued))).await;
    core.stop_turn(&running).await;
    for _ in 0..3 {
        sleep(after).await;
        core.crash().await;
        core = Core::reopen(&folder, thread.id).await;
    }
    soon("the last is answered", async || {
        let row = core.row(thread.id).await;
        row.status == ThreadStatus::Idle && row.retry.is_none() && core.said(thread.id).await.len() == 4
    })
    .await;
    assert_eq!(core.said(thread.id).await, ["/busy No room.", "One", "Two", "Three"], "cut after {after:?}");
    let answers = core.messages(thread.id).await;
    let given = answers.iter().filter(|said| words(&said.parts).contains("\"name\":\"note.txt\"")).count();
    assert_eq!(given, 3, "each has its file, cut after {after:?}");
    core.stop().await;
}

#[tokio::test]
async fn a_queue_goes_on_from_where_its_core_was_cut() {
    tokio::join!(
        is_cut(Duration::ZERO),
        is_cut(Duration::from_millis(5)),
        is_cut(Duration::from_millis(20)),
        is_cut(Duration::from_millis(60)),
        is_cut(Duration::from_millis(150)),
    );
}
