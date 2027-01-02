//! What a person writes: how it follows them from one device to another, and how it leaves by itself.

mod elsewhere;
mod held;
mod private;
mod queue;
mod ready;
mod stops;
mod terminal;

use self::queue::item;
use crate::{
    core::{Core, Folder, soon},
    threads::{hasten, purged},
};
use api::{
    Json, ThreadId,
    attachments::Release,
    code,
    composer::{self, Asset, AssetPutParams, Key, Named, PageParams, PutAnswer, Record, Section, Standing, Updated},
    messages::{Attachment, Kind},
    threads::{self, Thread, ThreadParams},
    turns::{self, Turn},
};
use base64::prelude::{BASE64_STANDARD, Engine};
use client::Client;
use serde_json::{Value, json};
use std::fs;

pub fn key(section: Section, id: impl ToString) -> Key {
    Key { section, id: id.to_string() }
}

/// The box of a conversation, with what is written in it and the prompts that wait.
fn written(text: &str, queued: Value) -> Value {
    json!({ "input": { "text": text, "attachments": [], "queued": queued, "paused": false } })
}

fn note(words: &str) -> Attachment {
    let data = BASE64_STANDARD.encode(words);
    Attachment { kind: Kind::File, mime_type: "text/plain".into(), data, name: Some("note.txt".into()) }
}

async fn try_put(client: &Client, key: &Key, seen: u64, value: Value) -> Result<PutAnswer, api::Problem> {
    let asked = json!({ "section": key.section, "id": key.id, "expectedRevision": seen, "value": value });
    client.call::<composer::Put>(&serde_json::from_value(asked).unwrap()).await
}

/// Writes a record over the revision that was seen, which has to be the last.
async fn put(client: &Client, key: &Key, seen: u64, value: Value) -> Record {
    let answer = try_put(client, key, seen, value).await.unwrap();
    assert!(answer.accepted, "{answer:?}");
    crate::core::record("result", "composer.put", &json!(answer).to_string());
    answer.record
}

/// Keeps a file, and gives what names it in a record.
pub async fn keep(core: &Core, file: Attachment) -> Value {
    let named =
        Named { kind: file.kind, mime_type: file.mime_type.clone(), name: file.name.clone(), asset_id: String::new() };
    let Asset { asset_id } =
        core.call::<composer::AssetPut>(AssetPutParams { attachment: file, incognito: false }).await;
    json!(Named { asset_id, ..named })
}

fn text(record: &Record) -> &str {
    record.value.as_ref().map_or("", |value| &value.input.text)
}

/// The prompts of a record that wait, and why the first one does.
pub fn waiting(record: &Record) -> (Vec<&str>, Option<&str>) {
    let queued = record.value.as_ref().map_or(&[][..], |value| &value.input.queued);
    let why = queued.first().and_then(|first| first.request.as_ref()?.failed.as_deref());
    (queued.iter().map(|item| &*item.text).collect(), why)
}

impl Core {
    /// A turn that waits for room, and so does whatever is queued behind it.
    async fn busy(&mut self, thread: ThreadId) -> Turn {
        let turn = self.prompt(thread, "/busy No room.").await;
        self.hear::<threads::Updated>(|threads::Updated(row)| json!(row)["retry"]["kind"] == "capacity").await;
        turn
    }

    /// The next record that says something else is waiting.
    async fn queue(&mut self, key: &Key, wanted: &[&str]) -> Record {
        self.hear::<Updated>(|Updated(record)| record.key == *key && waiting(record).0 == wanted).await.0
    }

    async fn next_finished(&mut self) -> Turn {
        self.hear::<turns::Finished>(|_| true).await.0
    }
}

#[tokio::test]
async fn what_is_written_on_one_device_goes_on_on_another() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let (phone, mut told) = core.another().await;
    let input = key(Section::Inputs, thread);
    assert_eq!(core.call::<composer::Get>(input.clone()).await.revision, 0);

    let mut value = written("From the desk", json!([]));
    value["input"]["attachments"] = json!([keep(&core, note("A list")).await]);
    // The core reads neither of these.
    value["input"]["editing"] = json!("msg");
    value["parked"] = json!(12);
    let desk = put(&core.client, &input, 0, value.clone()).await;
    let heard = loop {
        let event = told.next().await.unwrap();
        if event.is::<Updated>() {
            break event.read::<Updated>().unwrap().0;
        }
    };
    assert_eq!((heard.revision, json!(heard.value)), (desk.revision, value.clone()));

    // The phone has the file, and writes over what it saw.
    let Asset { asset_id } = serde_json::from_value(value["input"]["attachments"][0].clone()).unwrap();
    let file = core.call::<composer::AssetGet>(Asset { asset_id }).await;
    assert_eq!((file.data, file.name), (BASE64_STANDARD.encode("A list"), Some("note.txt".into())));
    let late = try_put(&phone, &input, 0, written("From the phone", json!([]))).await.unwrap();
    assert_eq!((late.accepted, late.record.revision, text(&late.record)), (false, 1, "From the desk"));
    assert_eq!(put(&phone, &input, 1, written("From both", json!([]))).await.revision, 2);

    // Emptied, it still says that an older copy is old.
    assert_eq!(put(&core.client, &input, 2, Value::Null).await.revision, 3);
    let late = try_put(&phone, &input, 2, written("From the train", json!([]))).await.unwrap();
    assert_eq!((late.accepted, late.record.revision, late.record.value.is_none()), (false, 3, true));
    // What is empty already is not written again.
    assert_eq!(put(&phone, &input, 3, Value::Null).await.revision, 3);
    core.stop().await;
}

#[tokio::test]
async fn a_long_box_is_not_sent_again_for_each_word_that_is_typed_in_it() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let (_older, mut whole) = core.another().await;
    let hello = json!({ "token": core.token, "protocolVersion": api::PROTOCOL, "client": { "name": "test", "version": "1" },
        "accepts": ["composer.revision", "something.new"] });
    let (modern, _, mut hints) = Client::open(&core.url, &serde_json::from_value(hello).unwrap()).await.unwrap();
    let (draft, long) = (key(Section::Drafts, "long"), "word ".repeat(14_000));
    let first = put(&core.client, &draft, 0, written(&long, json!([]))).await;
    let second = put(&core.client, &draft, 1, written(&format!("{long}more"), json!([]))).await;
    // What waits is told whole: it is the core that changes it.
    let mut value = written(&long, json!([item("a", "Go")]));
    value["input"]["paused"] = json!(true);
    let third = put(&core.client, &draft, 2, value).await;

    let next = async |events: &mut client::Events| loop {
        let event = events.next().await.unwrap();
        if event.name.starts_with("composer.") {
            break (event.name.clone(), serde_json::from_str::<Value>(event.text()).unwrap());
        }
    };
    for record in [&first, &second, &third] {
        assert_eq!(next(&mut whole).await, ("composer.updated".into(), json!(record)));
    }
    assert_eq!(next(&mut hints).await, ("composer.updated".into(), json!(first)));
    let hint = json!({ "section": "drafts", "id": "long", "revision": 2, "updatedAt": second.updated_at });
    assert_eq!(next(&mut hints).await, ("composer.revision".into(), hint));
    assert_eq!(next(&mut hints).await, ("composer.updated".into(), json!(third)));
    assert_eq!(modern.call::<composer::Get>(&draft).await.unwrap().revision, 3);

    // The one that writes had its answers, and hears of the others only.
    put(&modern, &key(Section::Drafts, "other"), 0, written("Hello", json!([]))).await;
    let heard = core.hear::<Updated>(|_| true).await.0;
    assert_eq!(heard.key.id, "other");
    core.stop().await;
}

#[tokio::test]
async fn a_client_reads_everything_that_is_written_page_by_page() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let long = "word ".repeat(600_000);
    for (id, text) in [("a", &*long), ("b", &*long), ("c", "short")] {
        put(&core.client, &key(Section::Drafts, id), 0, written(text, json!([]))).await;
    }
    let first = core.call::<composer::ListPage>(PageParams::default()).await;
    let rest = core.call::<composer::ListPage>(PageParams { after: first.next.clone() }).await;
    let ids = |records: &Json<Vec<Record>>| {
        records.read().unwrap().into_iter().map(|record| record.key.id).collect::<Vec<_>>().concat()
    };
    assert_eq!((ids(&first.records), first.next), ("a".into(), Some(key(Section::Drafts, "a"))));
    assert_eq!((ids(&rest.records), rest.next), ("bc".into(), None));
    assert_eq!(ids(&core.call::<composer::List>(api::Empty {}).await), "abc");
    core.stop().await;
}

#[tokio::test]
async fn a_file_stays_for_as_long_as_what_is_written_names_it() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let input = key(Section::Inputs, thread);
    let file = keep(&core, note("A list")).await;
    let mut value = written("Look.", json!([]));
    value["input"]["attachments"] = json!([file]);
    put(&core.client, &input, 0, value.clone()).await;
    core.crash().await;
    // Days later, for the core that opens the journal.
    let later = "UPDATE files SET until = 1 WHERE until IS NOT NULL; UPDATE timers SET at = 1;";
    folder.journal().execute_batch(later).unwrap();

    let mut core = Core::start(&folder).await;
    core.subscribe(thread).await;
    let Asset { asset_id } = serde_json::from_value(file).unwrap();
    core.call::<composer::AssetGet>(Asset { asset_id: asset_id.clone() }).await;
    // A client empties the box, then says the prompt that names the same file.
    put(&core.client, &input, 1, Value::Null).await;
    let sent = json!({ "threadId": thread, "prompt": "Look.", "attachments": [note("")], "attachmentIds": [asset_id] });
    let turn = core.ask::<turns::Start>(sent).await;
    core.finished(turn.id).await;

    // One that no record names can no longer be asked for, and one that is not there cannot be named.
    let gone = core.client.call::<composer::AssetGet>(&Asset { asset_id }).await.unwrap_err();
    assert_eq!(gone.code, code::NOT_FOUND);
    let mut odd = value.clone();
    odd["input"]["attachments"][0]["mimeType"] = json!("text");
    let refused = try_put(&core.client, &input, 2, odd).await.unwrap_err();
    assert!(refused.message.starts_with("composer.attachments: "), "{}", refused.message);
    value["input"]["attachments"][0]["assetId"] = json!("nothing");
    let refused = try_put(&core.client, &input, 2, value).await.unwrap_err();
    assert!(refused.message.contains("assetId"), "{}", refused.message);

    // Gone for good, the conversation takes both its files with it: the one that was said and the one that was not.
    let mut value = written("", json!([]));
    value["input"]["attachments"] = json!([keep(&core, note("Another")).await]);
    put(&core.client, &input, 2, value.clone()).await;
    core.call::<threads::Remove>(ThreadParams { thread_id: thread }).await;
    folder.journal().execute("UPDATE trash SET at = 1", []).unwrap();
    hasten(&core).await;
    purged(&folder).await;
    let refused = try_put(&core.client, &input, 0, value).await.unwrap_err();
    assert_eq!((refused.code, &refused.data.unwrap()["reason"]), (code::NOT_FOUND, &json!("thread-deleted")));
    let left = || fs::read_dir(folder.data().join("files")).unwrap().count();
    // Nobody is told when a file leaves the disk.
    soon("the files leave", async || left() == 0).await;
    core.stop().await;
}

/// The box says that it has a file no more a moment after the file was given back. One that was sent may be named later.
#[tokio::test]
async fn a_file_taken_out_of_the_box_leaves_soon() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let input = key(Section::Inputs, core.thread(&folder).await.id);
    for (seen, (words, is_back)) in [("Taken out", true), ("Sent", false)].into_iter().enumerate() {
        let (file, seen) = (keep(&core, note(words)).await, 2 * seen as u64);
        let id = file["assetId"].as_str().unwrap().to_string();
        let mut value = written("Look.", json!([]));
        value["input"]["attachments"] = json!([file]);
        put(&core.client, &input, seen, value).await;
        if is_back {
            core.ask::<Release>(json!({ "ids": [id] })).await;
        }
        put(&core.client, &input, seen + 1, written("Look.", json!([]))).await;
        let left = "SELECT until / 60000 - CAST(strftime('%s') AS INTEGER) / 60 FROM files WHERE id = ?1";
        let minutes: i64 = folder.journal().query_row(left, [&id], |row| row.get(0)).unwrap();
        assert!(if is_back { minutes <= 11 } else { minutes > 23 * 60 }, "{words}: {minutes} minutes");
    }
    core.stop().await;
}

#[tokio::test]
async fn a_request_is_known_in_its_own_conversation_only() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let (one, other) = (core.thread(&folder).await.id, core.thread(&folder).await.id);
    let asked = |thread, prompt: &str| json!({ "threadId": thread, "prompt": prompt, "clientRequestId": "again" });
    for thread in [one, other] {
        let told = core.ask::<composer::Enqueue>(asked(thread, "Hello")).await;
        assert_eq!(core.ask::<composer::Enqueue>(asked(thread, "Hello")).await.turn_id, told.turn_id);
        assert_eq!(core.ask::<turns::Start>(asked(thread, "Hello")).await.id, told.turn_id.unwrap());
        core.next_finished().await;
        assert_eq!(core.said(thread).await, ["Hello"], "once in each of them");
    }

    // The same for those that wait.
    let busy = [core.busy(one).await, core.busy(other).await];
    let asked = |thread| json!({ "threadId": thread, "prompt": "Later", "clientRequestId": "later" });
    for turn in &busy {
        for _ in 0..2 {
            assert_eq!(core.ask::<composer::Enqueue>(asked(turn.thread_id)).await.status, Standing::Queued);
        }
    }
    for turn in &busy {
        core.stop_turn(turn).await;
        core.queue(&key(Section::Inputs, turn.thread_id), &[]).await;
        core.next_finished().await;
        assert_eq!(core.ask::<composer::Enqueue>(asked(turn.thread_id)).await.status, Standing::Sent);
        assert_eq!(core.said(turn.thread_id).await, ["Hello", "/busy No room.", "Later"]);
    }
    core.stop().await;
}

#[tokio::test]
async fn a_draft_that_is_sent_becomes_a_conversation() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let choice = json!({ "providerId": "echo", "accountId": thread.account_id, "permissionMode": "plan", "model": null,
        "effort": null });
    let draft = |id: &str, text: &str| {
        let queued = json!([item(&format!("{id}-1"), "Begin"), item(&format!("{id}-2"), "Then this")]);
        let mut value = written(text, queued);
        value["draft"] = json!({ "projectId": thread.project_id, "worktree": false });
        value["choice"] = choice.clone();
        value
    };
    put(&core.client, &key(Section::Drafts, "one"), 0, draft("one", "Another idea")).await;
    let left = core.queue(&key(Section::Drafts, "one"), &[]).await;
    assert_eq!(text(&left), "Another idea");
    let began = core.hear::<threads::Updated>(|threads::Updated(row)| row.read().unwrap().id != thread.id).await;
    let began: Thread = began.0.read().unwrap();
    assert_eq!((json!(began.permission_mode), began.project_id), (json!("plan"), thread.project_id));
    core.queue(&key(Section::Inputs, began.id), &[]).await;
    let said = ["Begin", "Then this"].map(String::from);
    assert_eq!((&*began.title, core.said(began.id).await), ("Begin", said.to_vec()), "the first makes it, alone");

    // One that the core had yet to begin when it stopped.
    core.crash().await;
    let two = key(Section::Drafts, "two");
    let record = json!({ "section": "drafts", "id": "two", "revision": 1, "updatedAt": 1, "value": draft("two", "") });
    let sql = "INSERT INTO drafts (id, data) VALUES ('drafts/two', ?1)";
    folder.journal().execute(sql, [record.to_string()]).unwrap();
    let mut core = Core::start(&folder).await;
    // It may be gone before this client is there to be told.
    if core.call::<composer::Get>(two.clone()).await.value.is_some() {
        core.queue(&two, &[]).await;
    }
    let rows = core.ask::<threads::List>(json!({})).await.read().unwrap();
    assert_eq!(rows.len(), 3);

    // One that nobody chose an agent for stays.
    let mut value = draft("three", "");
    value["choice"] = Value::Null;
    let three = key(Section::Drafts, "three");
    put(&core.client, &three, 0, value).await;
    let held = core.hear::<Updated>(|Updated(record)| record.key == three && waiting(record).1.is_some()).await.0;
    assert!(waiting(&held).1.unwrap().starts_with("Choose an agent"), "{held:?}");

    // A client that lost the line before it heard of it sends all of it again. What waits there makes no other one.
    let mut value = draft("four", "Another idea");
    value["input"]["queued"][0]["text"] = json!("/busy No room.");
    let four = key(Section::Drafts, "four");
    put(&core.client, &four, 0, value.clone()).await;
    let left = core.queue(&four, &[]).await;
    let is_held = |threads::Updated(row): &threads::Updated| json!(row)["retry"]["kind"] == "capacity";
    let held: Thread = core.hear::<threads::Updated>(is_held).await.0.read().unwrap();
    let again = put(&core.client, &four, left.revision, value).await;
    assert_eq!((waiting(&again).0.len(), text(&again)), (0, "Another idea"));
    let stop = turns::StopParams { thread_id: held.id, expected_turn_id: None };
    assert!(core.call::<turns::Stop>(stop).await.stopped);
    core.queue(&key(Section::Inputs, held.id), &[]).await;
    core.stop().await;
}
