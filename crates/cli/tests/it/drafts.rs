//! What a person writes: how it follows them from one device to another, and how it leaves by itself.

use crate::{
    commands::boite,
    core::{Core, Folder, words},
    team::spawn,
    workspace::ask,
};
use api::{
    Json, ThreadId, branches, code,
    composer::{self, Asset, AssetPutParams, Key, Named, PageParams, PutAnswer, Record, Section, Standing, Updated},
    messages::{Attachment, Kind, Part, Role},
    permissions,
    threads::{self, Thread, ThreadParams},
    turns::{self, StopParams, ToolCompleted, Turn, TurnStatus},
};
use base64::prelude::{BASE64_STANDARD, Engine};
use client::Client;
use serde_json::{Value, json};
use std::fs;

fn key(section: Section, id: impl ToString) -> Key {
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
async fn keep(core: &Core, file: Attachment) -> Value {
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
fn waiting(record: &Record) -> (Vec<&str>, Option<&str>) {
    let queued = record.value.as_ref().map_or(&[][..], |value| &value.input.queued);
    let why = queued.first().and_then(|first| first.request.as_ref()?.failed.as_deref());
    (queued.iter().map(|item| &*item.text).collect(), why)
}

fn item(id: &str, text: &str) -> Value {
    json!({ "id": id, "text": text, "attachments": [] })
}

impl Core {
    /// A turn that waits for room, and so does whatever is queued behind it.
    async fn busy(&mut self, thread: ThreadId) -> Turn {
        let turn = self.prompt(thread, "/busy No room.").await;
        self.hear::<threads::Updated>(|threads::Updated(row)| json!(row)["retry"]["kind"] == "capacity").await;
        turn
    }

    async fn stop_turn(&mut self, turn: &Turn) {
        let stop = StopParams { thread_id: turn.thread_id, expected_turn_id: None };
        assert!(self.call::<turns::Stop>(stop).await.stopped);
        self.finished(turn.id).await;
    }

    /// The next record that says something else is waiting.
    async fn queue(&mut self, key: &Key, wanted: &[&str]) -> Record {
        self.hear::<Updated>(|Updated(record)| record.key == *key && waiting(record).0 == wanted).await.0
    }

    async fn next_finished(&mut self) -> Turn {
        self.hear::<turns::Finished>(|_| true).await.0
    }

    /// What people said in a conversation.
    async fn said(&self, thread: ThreadId) -> Vec<String> {
        let messages = self.messages(thread).await;
        messages.iter().filter(|said| said.head.role == Role::User).map(|said| words(&said.parts)).collect()
    }

    async fn reopen(folder: &Folder, thread: ThreadId) -> Self {
        let core = Self::start(folder).await;
        core.call::<threads::Subscribe>(ThreadParams { thread_id: thread }).await;
        core
    }
}

async fn row(core: &Core, thread: ThreadId) -> Thread {
    serde_json::from_value(core.open(thread).await).unwrap()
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
    core.call::<threads::Subscribe>(ThreadParams { thread_id: thread }).await;
    let Asset { asset_id } = serde_json::from_value(file).unwrap();
    core.call::<composer::AssetGet>(Asset { asset_id: asset_id.clone() }).await;
    // A client empties the box, then says the prompt that names the same file.
    put(&core.client, &input, 1, Value::Null).await;
    let sent = json!({ "threadId": thread, "prompt": "Look.", "attachments": [note("")], "attachmentIds": [asset_id] });
    let turn = core.call::<turns::Start>(serde_json::from_value(sent).unwrap()).await;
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
    let other = core.thread(&folder).await.id;
    core.call::<threads::Remove>(ThreadParams { thread_id: other }).await;
    let refused = try_put(&core.client, &input, 0, value).await.unwrap_err();
    assert_eq!((refused.code, &refused.data.unwrap()["reason"]), (code::NOT_FOUND, &json!("thread-deleted")));
    let left = || fs::read_dir(folder.data().join("files")).unwrap().count();
    // Nobody is told when a file leaves the disk.
    let cleared = async {
        while left() > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(crate::core::PATIENCE, cleared).await.expect("the files leave");
    core.stop().await;
}

#[tokio::test]
async fn what_waits_leaves_by_itself_and_once() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let input = key(Section::Inputs, thread.id);
    let running = core.busy(thread.id).await;
    let mut other = item("c", "Three");
    other["choice"] = json!({ "providerId": "echo", "accountId": thread.account_id, "permissionMode": "default",
        "model": "another", "effort": null });
    let file = keep(&core, note("A list")).await;
    let mut second = item("b", "Two");
    second["attachments"] = json!([file]);
    let queued = json!([item("a", "One"), second, other, item("d", "Four")]);
    let kept = put(&core.client, &input, 0, written("Not yet", queued)).await;
    assert_eq!(waiting(&kept), (vec!["One", "Two", "Three", "Four"], None));
    // A client sent the last one as well.
    core.prompt_as("d", thread.id, "Four").await;

    // The core stops while they wait, and nobody is there when it is back.
    core.crash().await;
    let mut core = Core::reopen(&folder, thread.id).await;
    core.stop_turn(&running).await;
    core.queue(&input, &["Three"]).await;
    let (joined, third) = (core.next_finished().await, core.next_finished().await);
    assert_eq!([joined.status, third.status], [TurnStatus::Done; 2]);
    assert_eq!(core.said(thread.id).await, ["/busy No room.", "Four", "One\n\nTwo", "Three"]);
    let models = [&joined, &third].map(|turn| turn.execution.model.as_deref());
    assert_eq!(models, [None, Some("another")], "{joined:?} {third:?}");
    assert_eq!(row(&core, thread.id).await.model, thread.model);
    let answers = core.messages(thread.id).await;
    assert!(answers.iter().any(|said| words(&said.parts).contains("note.txt")), "the agent has the file");

    // A client that saw none of it leave has it wait again.
    let left = core.call::<composer::Get>(input.clone()).await;
    assert_eq!((waiting(&left).0.len(), text(&left)), (0, "Not yet"));
    let again = put(&core.client, &input, left.revision, written("Not yet", json!([item("a", "One")]))).await;
    assert_eq!(waiting(&again).0.len(), 0);
    core.stop().await;
}

#[tokio::test]
async fn what_cannot_leave_stays_and_says_why() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let input = key(Section::Inputs, thread);
    let failed = core.prompt(thread, "/fail No.").await;
    core.finished(failed.id).await;

    // Nothing runs, so it is tried at once. It was meant for what that turn would have left.
    let mut first = item("a", "Go on");
    first["afterCompaction"] = json!(failed.id);
    let held = put(&core.client, &input, 0, written("", json!([first, item("b", "And on")]))).await;
    let (texts, why) = waiting(&held);
    assert_eq!(texts, ["Go on", "And on"]);
    assert!(why.unwrap().starts_with("The compaction before this message failed"), "{why:?}");
    assert!(held.value.as_ref().unwrap().input.paused);
    // Sent as it is, by the person who read that.
    let asked = json!({ "section": "inputs", "id": thread, "expectedRevision": held.revision, "value": held.value,
        "sendNow": true, "sendNowFor": "a" });
    let sent = core.call::<composer::Put>(serde_json::from_value(asked).unwrap()).await;
    assert_eq!(waiting(&sent.record), (vec!["And on"], None));
    assert_eq!(core.queue(&input, &[]).await.revision, sent.record.revision + 1);
    core.next_finished().await;

    // The plan is used up: it is waited for, and given up.
    let limit = item("c", "/limit 3600000");
    let seen = sent.record.revision + 1;
    put(&core.client, &input, seen, written("", json!([limit, item("d", "/loop look")]))).await;
    let held = core.queue(&input, &["/loop look"]).await;
    core.hear::<threads::Updated>(|threads::Updated(row)| json!(row)["retry"]["kind"] == "usage-limit").await;
    assert_eq!(core.call::<composer::Get>(input.clone()).await.revision, held.revision);
    core.call::<turns::CancelRetry>(ThreadParams { thread_id: thread }).await;
    let held = core.queue(&input, &["/loop look"]).await;
    assert!(waiting(&held).1.unwrap().contains("usage limit"), "{held:?}");
    // The person tries again, and it is refused for another reason.
    let mut value = json!(held.value);
    value["input"]["paused"] = json!(false);
    value["input"]["queued"][0]["request"].as_object_mut().unwrap().remove("failed");
    let held = put(&core.client, &input, held.revision, value).await;
    assert!(waiting(&held).1.unwrap().starts_with("Say how often"), "{held:?}");
    core.stop().await;
}

#[tokio::test]
async fn a_loop_begins_when_its_turn_comes() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let input = key(Section::Inputs, thread);
    let running = core.busy(thread).await;
    let mut first = item("a", "/loop 2x look");
    first["attachments"] = json!([keep(&core, note("The door is green.")).await]);
    put(&core.client, &input, 0, written("", json!([first, item("b", "And you?")]))).await;
    core.stop_turn(&running).await;
    // What a person asks for goes before the next one of the loop.
    for _ in 0..3 {
        assert_eq!(core.next_finished().await.status, TurnStatus::Done);
    }
    let said = core.messages(thread).await;
    let asked = said.iter().filter(|said| said.head.role != Role::Assistant).map(|said| words(&said.parts));
    let asked = asked.map(|said| said.lines().next().unwrap_or_default().to_string()).collect::<Vec<_>>();
    assert_eq!(asked, ["/busy No room.", "/loop 2x look", "And you?", "/loop 2x look"]);
    let with_file = said.iter().filter(|said| words(&said.parts).contains("note.txt")).count();
    assert_eq!(with_file, 1, "the file went with the first one: {said:?}");
    core.stop().await;
}

#[tokio::test]
async fn a_prompt_that_cannot_wait_takes_the_place_of_what_runs() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let input = key(Section::Inputs, thread);
    let running = core.busy(thread).await;
    let asked = json!({ "section": "inputs", "id": thread, "expectedRevision": 0,
        "value": written("", json!([item("a", "Now")])), "sendNow": true, "sendNowFor": "a" });
    core.call::<composer::Put>(serde_json::from_value(asked).unwrap()).await;
    assert_eq!(core.finished(running.id).await.status, TurnStatus::Stopped);
    core.queue(&input, &[]).await;
    assert_eq!(core.next_finished().await.status, TurnStatus::Done);
    assert_eq!(core.said(thread).await, ["/busy No room.", "Now"]);
    core.stop().await;
}

#[tokio::test]
async fn what_waits_joins_a_turn_when_a_call_of_it_ends() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let input = key(Section::Inputs, thread.id);
    let running = core.prompt(thread.id, "[permission] Then [tool:1] on [sleep:100][tool:1] at last").await;
    let asked = core.hear::<permissions::Requested>(|_| true).await.0;
    let mut other = item("b", "For another");
    other["choice"] = json!({ "providerId": "echo", "accountId": thread.account_id, "permissionMode": "default",
        "model": "another", "effort": null });
    put(&core.client, &input, 0, written("", json!([item("a", "Look here"), other]))).await;
    let answer = json!({ "requestId": asked.id, "decision": "allow" });
    core.call::<permissions::Answer>(serde_json::from_value(answer).unwrap()).await;

    let ended = core.hear::<ToolCompleted>(|event| event.turn_id == running.id).await;
    core.queue(&input, &["For another"]).await;
    assert_eq!(core.finished(running.id).await.status, TurnStatus::Done);
    let messages = core.messages(thread.id).await;
    let (message, part) = ended.boundary.split_once(':').unwrap();
    assert_eq!(message, messages[1].head.id.to_string());
    assert!(matches!(messages[1].parts[part.parse::<usize>().unwrap()].read(), Ok(Part::Tool(_))), "{part}");
    let said: Vec<_> = messages.iter().take(4).map(|said| (said.head.role, said.head.turn_id == running.id)).collect();
    let (user, agent) = ((Role::User, true), (Role::Assistant, true));
    assert_eq!(said, [user, agent, user, agent], "what it says next is below what it was told");
    assert_eq!(words(&messages[2].parts), "Look here");
    let answer = [&messages[1], &messages[3]].map(|said| words(&said.parts));
    assert!(answer.concat().contains("Look here\n") && answer[1].ends_with(" at last\n"), "{answer:?}");
    core.stop().await;
}

#[tokio::test]
async fn a_request_is_known_in_its_own_conversation_only() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let (one, other) = (core.thread(&folder).await.id, core.thread(&folder).await.id);
    let asked = |thread, prompt: &str| json!({ "threadId": thread, "prompt": prompt, "clientRequestId": "again" });
    for thread in [one, other] {
        let told = ask::<composer::Enqueue>(&core, asked(thread, "Hello")).await;
        assert_eq!(ask::<composer::Enqueue>(&core, asked(thread, "Hello")).await.turn_id, told.turn_id);
        assert_eq!(ask::<turns::Start>(&core, asked(thread, "Hello")).await.id, told.turn_id.unwrap());
        core.next_finished().await;
        assert_eq!(core.said(thread).await, ["Hello"], "once in each of them");
    }

    // The same for those that wait.
    let busy = [core.busy(one).await, core.busy(other).await];
    let asked = |thread| json!({ "threadId": thread, "prompt": "Later", "clientRequestId": "later" });
    for turn in &busy {
        for _ in 0..2 {
            assert_eq!(ask::<composer::Enqueue>(&core, asked(turn.thread_id)).await.status, Standing::Queued);
        }
    }
    for turn in &busy {
        core.stop_turn(turn).await;
        core.queue(&key(Section::Inputs, turn.thread_id), &[]).await;
        core.next_finished().await;
        assert_eq!(ask::<composer::Enqueue>(&core, asked(turn.thread_id)).await.status, Standing::Sent);
        assert_eq!(core.said(turn.thread_id).await, ["Hello", "/busy No room.", "Later"]);
    }
    core.stop().await;
}

#[tokio::test]
async fn what_waits_joins_a_turn_whose_next_call_began_at_once() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let input = key(Section::Inputs, thread);
    let running = core.prompt(thread, "[permission][tool:1][tool:60000]").await;
    let asked = core.hear::<permissions::Requested>(|_| true).await.0;
    put(&core.client, &input, 0, written("", json!([item("a", "Look here")]))).await;
    let answer = json!({ "requestId": asked.id, "decision": "allow" });
    core.call::<permissions::Answer>(serde_json::from_value(answer).unwrap()).await;

    core.queue(&input, &[]).await;
    assert_eq!(core.messages(thread).await[2].head.turn_id, running.id);
    core.stop_turn(&running).await;
    core.stop().await;
}

#[tokio::test]
async fn what_waits_in_a_conversation_put_away_stays_there() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let input = key(Section::Inputs, thread);

    // Put aside, it goes on by itself and stays aside.
    let running = core.busy(thread).await;
    put(&core.client, &input, 0, written("", json!([item("a", "One")]))).await;
    let until = Some(api::Time(api::Time::now().0 + 3_600_000));
    core.call::<threads::Snooze>(threads::SnoozeParams { thread_id: thread, until }).await;
    core.stop_turn(&running).await;
    let seen = core.queue(&input, &[]).await.revision;
    core.next_finished().await;
    assert_eq!(row(&core, thread).await.snoozed_until, until);

    // Archived, then deleted: nothing leaves, then or when it is back.
    let running = core.busy(thread).await;
    put(&core.client, &input, seen, written("", json!([item("b", "Two")]))).await;
    let archive = |archived| json!({ "threadId": thread, "archived": archived });
    core.call::<threads::Archive>(serde_json::from_value(archive(true)).unwrap()).await;
    core.finished(running.id).await;
    let kept = core.call::<composer::Get>(input.clone()).await;
    assert_eq!(waiting(&kept), (vec!["Two"], None));
    assert!(kept.value.unwrap().input.paused);
    // Nor does what a device that had not seen it writes there.
    let two = written("", json!([item("b", "Two")]));
    let held = put(&core.client, &input, kept.revision, two.clone()).await;
    assert!(waiting(&held).1.is_some_and(|why| why.starts_with("This conversation is archived")), "{held:?}");
    core.call::<threads::Archive>(serde_json::from_value(archive(false)).unwrap()).await;
    core.call::<threads::Remove>(ThreadParams { thread_id: thread }).await;
    put(&core.client, &input, held.revision, two.clone()).await;
    core.call::<api::trash::Restore>(ThreadParams { thread_id: thread }).await;
    let kept = core.call::<composer::Get>(input.clone()).await;
    assert_eq!(waiting(&kept), (vec!["Two"], None));
    assert!(kept.value.unwrap().input.paused);
    assert_eq!(core.said(thread).await.len(), 3);

    // It waits for the plan, which a person who goes back does not.
    core.call::<threads::Subscribe>(ThreadParams { thread_id: thread }).await;
    let limited = core.prompt(thread, "/limit 3600000").await;
    core.finished(limited.id).await;
    let kept = put(&core.client, &input, kept.revision, two).await;
    assert!(!kept.value.unwrap().input.paused);
    let first = core.messages(thread).await[0].head.id;
    let back = json!({ "threadId": thread, "messageId": first });
    core.call::<branches::Rewind>(serde_json::from_value(back).unwrap()).await;
    assert!(core.call::<composer::Get>(input).await.value.unwrap().input.paused);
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
    assert_eq!((&*began.title, core.said(began.id).await), ("Begin", vec!["Begin\n\nThen this".to_string()]));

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
    let rows = core.call::<threads::List>(serde_json::from_value(json!({})).unwrap()).await.read().unwrap();
    assert_eq!(rows.len(), 3);

    // One that nobody chose an agent for stays.
    let mut value = draft("three", "");
    value["choice"] = Value::Null;
    let three = key(Section::Drafts, "three");
    put(&core.client, &three, 0, value).await;
    let held = core.hear::<Updated>(|Updated(record)| record.key == three && waiting(record).1.is_some()).await.0;
    assert!(waiting(&held).1.unwrap().starts_with("Choose an agent"), "{held:?}");
    core.stop().await;
}

#[tokio::test]
async fn a_prompt_from_a_terminal_waits_behind_the_others() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let input = key(Section::Inputs, thread.id);
    let running = core.busy(thread.id).await;
    put(&core.client, &input, 0, written("Not yet", json!([item("a", "One")]))).await;
    let say = |request: &str, text: &str| {
        boite(&folder, &["thread", "send", &thread.id.to_string(), text, "--request-id", request])
    };
    assert_eq!(say("two", "Two").unwrap(), "request: two\nstatus: queued");
    assert_eq!(say("two", "Two").unwrap(), "request: two\nstatus: queued", "it is there once");
    assert!(say("two", "Other").unwrap_err().contains("already used for different content"));
    let kept = core.call::<composer::Get>(input.clone()).await;
    assert_eq!((waiting(&kept).0, text(&kept)), (vec!["One", "Two"], "Not yet"));

    core.stop_turn(&running).await;
    core.queue(&input, &[]).await;
    core.next_finished().await;
    assert!(say("two", "Two").unwrap().starts_with("request: two\nstatus: sent\nturn: "));
    // Nothing is in the way of this one.
    assert!(say("three", "Three").unwrap().contains("status: sent"));
    core.next_finished().await;
    assert_eq!(core.said(thread.id).await, ["/busy No room.", "One", "Two", "Three"], "from two places");

    let private = core.incognito("echo").await;
    let running = core.busy(private.id).await;
    let asked = json!({ "threadId": private.id, "prompt": "Secret plan", "clientRequestId": "four" });
    let told = ask::<composer::Enqueue>(&core, asked.clone()).await;
    assert_eq!(told.status, Standing::Queued);
    assert!(folder.holding("Secret plan").is_empty(), "nothing of it is written");
    core.stop_turn(&running).await;
    core.next_finished().await;
    assert_eq!(ask::<composer::Enqueue>(&core, asked).await.turn_id, told.turn_id);

    let child = spawn(&core, thread.id, "A short answer").await;
    core.hear::<turns::Finished>(|event| event.0.thread_id == child).await;
    ask::<threads::Archive>(&core, json!({ "threadId": child, "onlyIfIdle": true })).await;
    let asked = json!({ "threadId": child, "prompt": "One more thing", "clientRequestId": "five" });
    assert_eq!(ask::<composer::Enqueue>(&core, asked).await.status, Standing::Sent);
    assert!(!row(&core, child).await.archived, "it is brought back");
    core.stop().await;
}
