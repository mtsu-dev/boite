//! A core that ends while the prompts of a queue leave one after the other.

use super::{keep, key, note, put, queue::item, waiting, written};
use crate::core::{Core, Folder, repository, slow_checkout, soon, words};
use api::{
    composer::{self, Section},
    messages::Role,
    threads::{self, ThreadStatus},
    turns::TurnStatus,
};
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

#[tokio::test]
async fn a_prompt_whose_agent_never_began_goes_before_the_next_one() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let mut first = item("One", "/pause 1500\nOne");
    first["attachments"] = json!([keep(&core, note("The list")).await]);
    let mut second = item("Two", "Two");
    second["choice"] = json!({ "providerId": "echo", "accountId": thread.account_id, "permissionMode": "default",
        "model": thread.model, "effort": "low" });
    put(&core.client, &key(Section::Inputs, thread.id), 0, written("", json!([first, second]))).await;
    let has_begun = "SELECT 1 FROM runs WHERE data ->> '$.turn' IS NOT NULL";
    soon("its agent has it", async || folder.journal().query_row(has_begun, [], |_| Ok(())).is_ok()).await;
    core.crash().await;
    // The core went before the host had heard of the agent that its journal knows.
    folder.journal().execute("UPDATE runs SET data = json_set(data, '$.child', 1, '$.read', 0)", []).unwrap();
    let mut core = Core::reopen(&folder, thread.id).await;
    let (one, two) = (core.next_end(thread.id).await, core.next_end(thread.id).await);
    assert_eq!([one.status, two.status], [TurnStatus::Done; 2], "{one:?} {two:?}");
    let answers = core.messages(thread.id).await;
    let said: Vec<_> =
        answers.iter().filter(|said| said.head.role == Role::Assistant).map(|said| words(&said.parts)).collect();
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said[0].contains("One") && said[0].contains("note.txt") && said[1].contains("Two"), "{said:?}");
    core.stop().await;
}

#[tokio::test]
async fn a_draft_whose_folder_was_being_made_begins_when_boite_is_back() {
    let folder = Folder::new();
    let begun = slow_checkout(&repository(&folder), 90);
    let core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let mut value = written("", json!([item("one", "Begin")]));
    value["draft"] = json!({ "projectId": thread.project_id, "worktree": true });
    value["choice"] = json!({ "providerId": "echo", "accountId": thread.account_id, "permissionMode": "default",
        "model": null, "effort": null });
    let draft = key(Section::Drafts, "one");
    put(&core.client, &draft, 0, value).await;
    soon("its folder is being made", async || begun.exists()).await;
    core.stop().await;

    let core = Core::start(&folder).await;
    soon("it began", async || {
        let record = core.call::<composer::Get>(draft.clone()).await;
        assert_eq!(waiting(&record).1, None, "nobody has to send it again");
        record.value.is_none()
    })
    .await;
    let rows = core.ask::<threads::List>(json!({})).await.read().unwrap();
    let began: Vec<_> = rows.iter().filter(|row| row.id != thread.id).collect();
    assert_eq!(began.len(), 1, "{began:?}");
    assert_eq!((&*began[0].title, began[0].branch.is_some()), ("Begin", true));
    core.stop().await;
}
