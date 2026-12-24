//! What waits in a conversation that nothing runs in.

use super::{item, key, put, waiting, written};
use crate::{
    core::{Core, Folder, soon},
    turns::turns,
};
use api::{
    Time,
    composer::{self, Section, Standing},
    messages::PartChanged,
    turns::TurnStatus,
};
use serde_json::json;
use std::fs;

#[tokio::test]
async fn a_prompt_for_a_folder_that_is_gone_waits_and_says_so() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let row = core.thread(&folder).await;
    let input = key(Section::Inputs, row.id);
    fs::remove_dir_all(&row.cwd).unwrap();
    let asked = json!({ "threadId": row.id, "prompt": "Keep this", "clientRequestId": "one" });
    let sent = core.ask::<composer::Enqueue>(asked.clone()).await;
    assert_eq!((sent.status, sent.turn_id), (Standing::Queued, None));
    soon("it says why it waits", async || {
        waiting(&core.call::<composer::Get>(input.clone()).await).1.is_some_and(|why| why.contains(&row.cwd))
    })
    .await;
    let told = core.ask::<composer::Enqueue>(asked).await;
    assert!(told.status == Standing::Held && told.reason.as_ref().unwrap().contains(&row.cwd), "{told:?}");
    let now = core.row(row.id).await;
    assert!(now.folder_gone.is_some() && now.recovery.is_none(), "a person is asked for a folder: {now:?}");
    assert!(core.said(row.id).await.is_empty(), "there is no turn");

    // It goes once the folder is back and a person says so.
    fs::create_dir_all(&row.cwd).unwrap();
    let kept = core.call::<composer::Get>(input.clone()).await;
    let mut value = json!(kept.value);
    value["input"]["paused"] = json!(false);
    put(&core.client, &input, kept.revision, value).await;
    assert_eq!(core.next_finished().await.status, TurnStatus::Done);
    assert_eq!(core.said(row.id).await, ["Keep this"]);
    assert!(core.row(row.id).await.folder_gone.is_none());
    core.stop().await;
}

#[tokio::test]
async fn a_prompt_left_in_a_free_conversation_goes_when_boite_is_back() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let input = key(Section::Inputs, thread);
    let mut value = written("", json!([item("a", "And then?")]));
    value["input"]["paused"] = json!(true);
    put(&core.client, &input, 0, value).await;
    core.crash().await;
    // Its last turn ended when that core was about to leave, and nothing begins then.
    let is_free = "UPDATE drafts SET data = json_set(data, '$.value.input.paused', json('false'))";
    assert_eq!(folder.journal().execute(is_free, []).unwrap(), 1);
    let core = Core::reopen(&folder, thread).await;
    soon("it left", async || core.said(thread).await == ["And then?"]).await;
    core.stop().await;
}

/// The turn that was cut ended when Boite was last there. What waited for it begins now.
#[tokio::test]
async fn what_waited_for_a_closed_boite_begins_when_it_opens() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.prompt(thread, "/slow 60000\nfar away").await;
    core.hear::<PartChanged>(|_| true).await;
    put(&core.client, &key(Section::Inputs, thread), 0, written("", json!([item("a", "And then?")]))).await;
    core.stop().await;
    let earlier = "UPDATE runs SET data = json_set(data, '$.seen', json_extract(data, '$.seen') - 1800000)";
    assert_eq!(folder.journal().execute(earlier, []).unwrap(), 1);

    let opened = Time::now();
    let core = Core::reopen(&folder, thread).await;
    soon("both are over", async || {
        let turns = turns(&core, thread).await;
        turns.len() == 2 && turns.iter().all(|turn| turn.finished_at.is_some())
    })
    .await;
    let (cut, next) = (&turns(&core, thread).await[0], &turns(&core, thread).await[1]);
    assert_eq!([cut.status, next.status], [TurnStatus::Stopped, TurnStatus::Done]);
    assert!(cut.finished_at.unwrap() < opened && next.started_at.unwrap() >= opened, "{cut:?} {next:?}");
    core.stop().await;
}
