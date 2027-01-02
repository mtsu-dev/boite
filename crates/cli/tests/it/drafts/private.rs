//! What a person wants no trace of: only the connection it was written on has it, and only while it lasts.

use super::{item, key, note, put, text, try_put, waiting, written};
use crate::{
    core::{Core, Folder, soon, words},
    devices::{paired, paired_as},
};
use api::{
    Empty, code,
    composer::{self, Asset, AssetPutParams, PageParams, Record, Section, Updated},
    messages::Role,
    projects,
    threads::{self, ThreadParams},
};
use client::Client;
use serde_json::{Value, json};

/// A file only this connection has, as a record names it.
async fn hide(client: &Client, text: &str) -> Value {
    let asked = AssetPutParams { attachment: note(text), incognito: true };
    let Asset { asset_id } = client.call::<composer::AssetPut>(&asked).await.unwrap();
    json!({ "kind": "file", "mimeType": "text/plain", "name": "note.txt", "assetId": asset_id })
}

fn hidden(text: &str, files: Value, queued: Value) -> Value {
    let mut value = written(text, queued);
    value["input"]["attachments"] = files;
    value["draft"] = json!({ "projectId": null, "worktree": false, "incognito": true });
    value
}

fn kept(folder: &Folder) -> i64 {
    let count = "SELECT (SELECT count(*) FROM drafts) + (SELECT count(*) FROM files)";
    folder.journal().query_row(count, [], |row| row.get(0)).unwrap()
}

#[tokio::test]
async fn a_private_draft_is_in_memory_for_the_connection_that_wrote_it() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let (owner, _) = core.another().await;
    let (other, mut told) = core.another().await;
    let draft = key(Section::Drafts, "secret");
    let file = hide(&owner, "A secret").await;
    let id = Asset { asset_id: file["assetId"].as_str().unwrap().into() };
    assert!(id.asset_id.starts_with("private-"), "{id:?}");
    let record = put(&owner, &draft, 0, hidden("Between us", json!([file]), json!([]))).await;
    assert_eq!((record.private_mode, record.revision), (Some(true), 1));
    let record = put(&owner, &draft, 1, hidden("Between us two", json!([file]), json!([]))).await;

    // It is all there for who wrote it.
    let list = async |client: &Client| client.call::<composer::List>(&Empty {}).await.unwrap().read().unwrap();
    let mine: Vec<Record> = list(&owner).await;
    assert_eq!(mine.iter().map(text).collect::<Vec<_>>(), [text(&record)]);
    let page = owner.call::<composer::ListPage>(&PageParams::default()).await.unwrap();
    assert_eq!(page.records.read().unwrap().len(), 1);
    assert_eq!(owner.call::<composer::AssetGet>(&id).await.unwrap().data, note("A secret").data);

    // Nobody else has any of it, nor can write over it, nor name its file.
    assert_eq!(list(&other).await.len(), 0);
    let refused = [
        other.call::<composer::Get>(&draft).await.unwrap_err(),
        try_put(&other, &draft, 0, written("Mine", json!([]))).await.unwrap_err(),
        other.call::<composer::AssetGet>(&id).await.unwrap_err(),
        try_put(&other, &key(Section::Drafts, "theirs"), 0, hidden("", json!([file]), json!([]))).await.unwrap_err(),
    ];
    assert_eq!(refused.each_ref().map(|problem| problem.code), [code::NOT_FOUND; 4], "{refused:?}");
    assert!(refused[0].message.contains("private composer"), "{refused:?}");
    // One that anybody may read keeps nothing that is not on the disk, and does not become a secret afterwards.
    let open = key(Section::Drafts, "open");
    let mut value = written("For all", json!([]));
    value["input"]["attachments"] = json!([file]);
    let refused = try_put(&owner, &open, 0, value).await.unwrap_err();
    assert!(refused.message.contains("requires an incognito record"), "{refused:?}");
    put(&owner, &open, 0, written("For all", json!([]))).await;
    let refused = try_put(&owner, &open, 1, hidden("For none", json!([]), json!([]))).await.unwrap_err();
    assert!(refused.message.contains("cannot become incognito"), "{refused:?}");

    // All the others ever heard is of the open one.
    let heard = loop {
        let event = told.next().await.unwrap();
        if event.is::<Updated>() {
            break event.read::<Updated>().unwrap().0;
        }
    };
    assert_eq!(heard.key, open);
    assert_eq!(kept(&folder), 1);

    // A file goes once no box names it.
    put(&owner, &draft, 2, hidden("Between us", json!([]), json!([]))).await;
    let refused = try_put(&owner, &draft, 3, hidden("", json!([file]), json!([]))).await.unwrap_err();
    assert!(refused.message.contains("Attach it again"), "{refused:?}");

    // It leaves with its connection.
    drop(owner);
    soon("the draft leaves", async || other.call::<composer::Get>(&draft).await.is_ok_and(|it| it.revision == 0)).await;
    core.stop().await;
}

#[tokio::test]
async fn a_private_draft_becomes_a_private_conversation() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let drafts = core.call::<projects::Drafts>(Empty {}).await;
    let account = core.account("echo").await.unwrap();
    let mut first = item("a", "Between us");
    first["attachments"] = json!([hide(&core.client, "A secret").await]);
    let mut value = hidden("And later", json!([]), json!([first, item("b", "And nobody else")]));
    value["draft"]["projectId"] = json!(drafts.id);
    value["choice"] = json!({ "providerId": "echo", "accountId": account.id, "permissionMode": "default",
        "model": null, "effort": null });
    let draft = key(Section::Drafts, "secret");
    put(&core.client, &draft, 0, value).await;

    // The box of the conversation is told first, or a client would show the conversation without its prompt.
    let mut told = vec![];
    let moved = loop {
        let event = core.events.next().await.unwrap();
        told.push(event.name.clone());
        if event.is::<Updated>() {
            let Updated(record) = event.read().unwrap();
            if record.key.section == Section::Inputs {
                break record;
            }
        }
    };
    assert!(!told.iter().any(|name| name == "thread.created"), "{told:?}");
    assert_eq!((moved.private_mode, waiting(&moved).0), (Some(true), vec!["Between us", "And nobody else"]));
    let thread = moved.key.id.parse().unwrap();
    let left = core.hear::<Updated>(|Updated(record)| record.key == draft).await.0;
    assert_eq!((left.private_mode, text(&left)), (Some(true), "And later"));
    core.next_finished().await;
    let row = core.row(thread).await;
    assert!(row.incognito, "{row:?}");
    let messages = core.messages(thread).await;
    let said = messages.iter().find(|said| said.head.role == Role::User).unwrap();
    assert_eq!((words(&said.parts), said.parts.len()), ("Between us".into(), 2));
    let boxes = "SELECT count(*) FROM drafts";
    assert_eq!(folder.journal().query_row(boxes, [], |row| row.get::<_, i64>(0)).unwrap(), 0);

    // What is written in it is as private.
    let input = key(Section::Inputs, thread);
    let seen = core.call::<composer::Get>(input.clone()).await.revision;
    let record = put(&core.client, &input, seen, written("More", json!([]))).await;
    assert_eq!(record.private_mode, Some(true));
    core.call::<threads::Remove>(ThreadParams { thread_id: thread }).await;
    assert_eq!(core.call::<composer::Get>(input).await.revision, 0);
    core.stop().await;
}

#[tokio::test]
async fn what_waits_in_an_archived_project_goes_when_it_is_back() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let project = thread.project_id.unwrap();
    core.ask::<projects::Archive>(json!({ "projectId": project })).await;
    let input = key(Section::Inputs, thread.id);
    let held = put(&core.client, &input, 0, written("", json!([item("a", "Wait for me")]))).await;
    assert_eq!(waiting(&held), (vec!["Wait for me"], None));
    assert!(!held.value.unwrap().input.paused);
    let draft = key(Section::Drafts, "new");
    let mut value = written("", json!([item("b", "And for me")]));
    value["draft"] = json!({ "projectId": project, "worktree": false });
    value["choice"] = json!({ "providerId": "echo", "accountId": thread.account_id, "permissionMode": "default",
        "model": null, "effort": null });
    put(&core.client, &draft, 0, value).await;

    // It is added again: that brings it back as well.
    core.ask::<projects::Add>(json!({ "path": thread.cwd })).await;
    core.queue(&input, &[]).await;
    let made = core.hear::<threads::Created>(|_| true).await.0.read().unwrap();
    core.subscribe(made.id).await;
    soon("both are said", async || {
        core.said(thread.id).await == ["Wait for me"] && core.said(made.id).await == ["And for me"]
    })
    .await;
    core.stop().await;
}

/// The core makes the conversation of what a phone wrote, and it is the phone's all the same.
#[tokio::test]
async fn a_private_draft_of_a_phone_becomes_a_conversation_of_that_phone() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let (phone, mut events) = paired_as(&core, "pwa").await;
    let other = paired(&core).await;
    let drafts = core.call::<projects::Drafts>(Empty {}).await;
    let account = core.account("echo").await.unwrap();
    let mut value = hidden("", json!([]), json!([item("a", "Between us")]));
    value["draft"]["projectId"] = json!(drafts.id);
    value["choice"] = json!({ "providerId": "echo", "accountId": account.id, "permissionMode": "default",
        "model": null, "effort": null });
    put(&phone, &key(Section::Drafts, "secret"), 0, value).await;
    let thread = loop {
        let event = events.next().await.unwrap();
        if event.is::<Updated>() {
            let Updated(record) = event.read().unwrap();
            if record.key.section == Section::Inputs {
                break record.key.id;
            }
        }
    };
    core.next_finished().await;
    let asked = json!({ "threadId": thread });
    phone.raw("threads.get", &asked).await.unwrap();
    core.client.raw("threads.get", &asked).await.unwrap();
    assert_eq!(other.raw("threads.get", &asked).await.unwrap_err().code, code::NOT_FOUND);
    core.stop().await;
}
