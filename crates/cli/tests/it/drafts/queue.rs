//! What is written while an agent works, and waits for it.

use super::{keep, key, note, put, text, try_put, waiting, written};
use crate::{
    commands::boite,
    core::{Core, Folder, PIXEL, soon, words},
    providers::describe,
    team::spawn,
};
use api::{
    accounts, branches,
    composer::{self, Record, Section, Standing, Updated},
    messages::{Part, Role},
    permissions,
    threads::{self, PermissionMode, Thread, ThreadParams},
    turns::{self, ToolCompleted, TurnStatus},
};

use serde_json::{Value, json};

pub fn item(id: &str, text: &str) -> Value {
    json!({ "id": id, "text": text, "attachments": [] })
}

#[tokio::test]
async fn what_waits_leaves_by_itself_and_once() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let input = key(Section::Inputs, thread.id);
    // A client sent the last one already.
    let sent = core.prompt_as("d", thread.id, "Four").await;
    core.finished(sent.id).await;
    let running = core.busy(thread.id).await;
    let mut other = item("c", "Three");
    other["choice"] = json!({ "providerId": "echo", "accountId": thread.account_id, "permissionMode": "default",
        "model": thread.model, "effort": "low" });
    let file = keep(&core, note("A list")).await;
    let mut second = item("b", "Two");
    second["attachments"] = json!([file]);
    let queued = json!([item("a", "One"), second, other, item("d", "Four")]);
    let kept = put(&core.client, &input, 0, written("Not yet", queued)).await;
    assert_eq!(waiting(&kept), (vec!["One", "Two", "Three"], None));

    // The core stops while they wait, and nobody is there when it is back.
    core.crash().await;
    let mut core = Core::reopen(&folder, thread.id).await;
    core.stop_turn(&running).await;
    core.queue(&input, &["Three"]).await;
    let (joined, third) = (core.next_finished().await, core.next_finished().await);
    assert_eq!([joined.status, third.status], [TurnStatus::Done; 2]);
    assert_eq!(core.said(thread.id).await, ["Four", "/busy No room.", "One\n\nTwo", "Three"]);
    let efforts = [&joined, &third].map(|turn| turn.execution.effort.as_deref());
    assert_eq!(efforts, [thread.effort.as_deref(), Some("low")], "{joined:?} {third:?}");
    assert_eq!(core.row(thread.id).await.effort, thread.effort);
    let answers = core.messages(thread.id).await;
    assert!(answers.iter().any(|said| words(&said.parts).contains("note.txt")), "the agent has the file");

    // A client that saw none of it leave has it wait again.
    let left = core.call::<composer::Get>(input.clone()).await;
    assert_eq!((waiting(&left).0.len(), text(&left)), (0, "Not yet"));
    let again = put(&core.client, &input, left.revision, written("Not yet", json!([item("a", "One")]))).await;
    assert_eq!(waiting(&again).0.len(), 0);
    core.stop().await;
}

/// A client sent it and lost the line, and the person deleted it on another device meanwhile.
#[tokio::test]
async fn what_was_taken_out_is_not_put_back_by_a_client_that_did_not_hear_of_it() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let input = key(Section::Inputs, thread.id);
    let running = core.busy(thread.id).await;
    let both = || written("", json!([item("a", "One"), item("b", "Two")]));
    let sent = put(&core.client, &input, 0, both()).await;
    let left = put(&core.client, &input, sent.revision, written("", json!([item("b", "Two")]))).await;
    let asked = |unheard: Value| {
        json!({ "section": "inputs", "id": thread.id, "expectedRevision": left.revision, "value": both(),
            "unheard": unheard })
    };
    let again = core.ask::<composer::Put>(asked(json!(["a", "b"]))).await.record;
    assert_eq!(waiting(&again).0, ["Two"]);
    // Who takes it out to change it, and lets it wait after all, knows of it.
    let back = put(&core.client, &input, again.revision, both()).await;
    assert_eq!(waiting(&back).0, ["One", "Two"]);
    core.stop_turn(&running).await;
    core.queue(&input, &[]).await;
    core.stop().await;
}

#[tokio::test]
async fn what_cannot_leave_stays_and_says_why() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let input = key(Section::Inputs, thread);
    let failed = core.turn(thread, "/fail No.").await;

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
    let sent = core.ask::<composer::Put>(asked).await;
    assert_eq!(waiting(&sent.record), (vec!["And on"], None));
    assert_eq!(core.queue(&input, &[]).await.revision, sent.record.revision + 1);
    core.next_finished().await;

    // Or sent at once by a person who had not read it yet.
    let mut value = written("", json!([item("e", "As it is")]));
    value["input"]["queued"][0]["afterCompaction"] = json!(failed.id);
    let asked = json!({ "section": "inputs", "id": thread, "expectedRevision": sent.record.revision + 1, "value": value,
        "sendNow": true });
    let sent = core.ask::<composer::Put>(asked).await;
    assert_eq!(waiting(&sent.record), (vec![], None));
    core.next_finished().await;

    // The plan is used up: it is waited for, and given up.
    let limit = item("c", "/limit 3600000");
    let seen = sent.record.revision;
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
    let Thread { id: thread, account_id, model, effort, .. } = core.thread(&folder).await;
    let input = key(Section::Inputs, thread);
    let running = core.busy(thread).await;
    let mut first = item("a", "/loop 2x look");
    first["attachments"] = json!([keep(&core, note("The door is green.")).await]);
    first["choice"] = json!({ "providerId": "echo", "accountId": account_id, "permissionMode": "default",
        "model": model, "effort": "low" });
    put(&core.client, &input, 0, written("", json!([first, item("b", "And you?")]))).await;
    core.stop_turn(&running).await;
    // What a person asks for goes before the next one of the loop.
    let mut efforts = vec![];
    for _ in 0..3 {
        let turn = core.next_finished().await;
        assert_eq!(turn.status, TurnStatus::Done);
        efforts.push(turn.execution.effort);
    }
    let low = Some("low".to_string());
    assert_eq!(efforts, [low.clone(), effort, low], "all of a loop runs on what it was written for");
    let said = core.messages(thread).await;
    let asked = said.iter().filter(|said| said.head.role != Role::Assistant).map(|said| words(&said.parts));
    let asked = asked.map(|said| said.lines().next().unwrap_or_default().to_string()).collect::<Vec<_>>();
    assert_eq!(asked, ["/busy No room.", "/loop 2x look", "And you?", "/loop 2x look"]);
    let with_file = said.iter().filter(|said| words(&said.parts).contains("note.txt")).count();
    assert_eq!(with_file, 1, "the file went with the first one: {said:?}");
    core.stop().await;
}

#[tokio::test]
async fn a_picture_of_a_loop_is_for_the_agent_it_was_written_for() {
    let folder = Folder::new();
    let can = json!({
        "approvals": true, "hooks": false, "checkpoint": false, "images": false, "planMode": false, "resume": true,
    });
    let program = json!([{ "kind": "file", "value": env!("CARGO_BIN_EXE_boite") }]);
    describe(&folder, "blind", program, json!({ "capabilities": can }));
    let mut core = Core::start(&folder).await;
    let [seeing, blind] = [core.thread(&folder).await, core.thread_with(&folder, "blind").await];
    let picture = json!({ "kind": "image", "mimeType": "image/png", "data": PIXEL, "name": "dot.png" });
    let picture = keep(&core, serde_json::from_value(picture).unwrap()).await;
    let asked = |on: &Thread| {
        let mut asked = item(&on.id.to_string(), "/loop 1x look");
        asked["attachments"] = json!([picture]);
        asked["choice"] = json!({ "providerId": on.provider_id, "accountId": on.account_id,
            "permissionMode": "default", "model": null, "effort": null });
        written("", json!([asked]))
    };
    put(&core.client, &key(Section::Inputs, blind.id), 0, asked(&seeing)).await;
    let turn = core.next_end(blind.id).await;
    assert_eq!((turn.status, turn.execution.account_id), (TurnStatus::Done, seeing.account_id));
    let input = key(Section::Inputs, seeing.id);
    put(&core.client, &input, 0, asked(&blind)).await;
    let is_held = |event: &Updated| event.0.key == input && waiting(&event.0).1.is_some();
    let held = core.hear::<Updated>(is_held).await.0;
    assert!(waiting(&held).1.unwrap().contains("blind takes no images"), "{held:?}");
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
    core.ask::<composer::Put>(asked).await;
    assert_eq!(core.finished(running.id).await.status, TurnStatus::Stopped);
    core.queue(&input, &[]).await;
    assert_eq!(core.next_finished().await.status, TurnStatus::Done);
    assert_eq!(core.said(thread).await, ["/busy No room.", "Now"]);
    let talk = core.ask::<api::talk::Get>(json!({ "threadId": thread })).await;
    assert!(!talk.config.paused, "a person wrote since that stop: letters wake the agent again");
    core.stop().await;
}

#[tokio::test]
async fn what_waits_joins_a_turn_when_a_call_of_it_ends() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let input = key(Section::Inputs, thread.id);
    let running = core.prompt(thread.id, "[permission] Then [tool:1] on\n/hear\n[tool:1] at last").await;
    let asked = core.hear::<permissions::Requested>(|_| true).await.0;
    let mut other = item("b", "For another");
    other["choice"] = json!({ "providerId": "echo", "accountId": thread.account_id, "permissionMode": "default",
        "model": thread.model, "effort": "low" });
    put(&core.client, &input, 0, written("", json!([item("a", "Look here"), other]))).await;
    // Other permissions answer what was asked, and leave the prompt for this turn.
    core.change(thread.id, json!({ "permissionMode": "yolo" })).await;
    core.hear::<permissions::Resolved>(|answered| answered.request_id == asked.id).await;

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
    assert!(answer.concat().contains("Look here") && answer[1].ends_with(" at last"), "{answer:?}");
    core.stop().await;
}

#[tokio::test]
async fn what_waits_does_so_until_the_agent_reads_it() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let input = key(Section::Inputs, thread);
    let running = core.prompt(thread, "[permission][tool:1][tool:4000] on\n[tool:4000][tool:60000]").await;
    let asked = core.hear::<permissions::Requested>(|_| true).await.0;
    put(&core.client, &input, 0, written("", json!([item("a", "Look here")]))).await;
    core.allow(asked.id).await;

    let ended = core.hear::<ToolCompleted>(|event| event.turn_id == running.id).await.boundary;
    // Its next call has begun: it was told, and has not read it. Until the word has left, it can be changed.
    let word = "SELECT count(*) FROM commands WHERE data ->> '$.Steer.added' < 0";
    soon("it is told", async || folder.journal().query_row(word, [], |row| row.get::<_, i64>(0)).unwrap() == 0).await;
    let left = core.call::<composer::Get>(input.clone()).await;
    assert_eq!(waiting(&left).0, ["Look here"]);
    assert_eq!(core.said(thread).await.len(), 1, "only the prompt of the turn is said: {ended}");
    // Nor has it what comes since, wherever that was written.
    let both = json!([item("a", "Look here"), item("b", "And here")]);
    let late = put(&core.client, &input, left.revision, written("", both)).await;
    assert_eq!(waiting(&late), (vec!["Look here", "And here"], None));
    // It would read the old words, and the new ones would go with them.
    let other = [json!([item("a", "Look there"), item("b", "And here")]), json!([item("b", "And here")])];
    for value in [written("", other[0].clone()), written("", other[1].clone()), json!(null)] {
        let refused = try_put(&core.client, &input, late.revision, value).await.unwrap_err();
        assert!(refused.message.starts_with("The agent already has this prompt"), "{refused:?}");
    }
    assert_eq!(waiting(&core.call::<composer::Get>(input.clone()).await), (vec!["Look here", "And here"], None));
    let one = json!([item("a", "Look here")]);
    put(&core.client, &input, late.revision, written("", one)).await;
    // It reads it between two calls, in this turn.
    let left = core.queue(&input, &[]).await;
    let said: Vec<_> = core.messages(thread).await.into_iter().filter(|said| said.head.role == Role::User).collect();
    assert_eq!((said.len(), &*words(&said[1].parts), said[1].head.turn_id), (2, "Look here", running.id));
    // The other is told as the last call begins, which it does not live to see the end of.
    put(&core.client, &input, left.revision, written("", json!([item("c", "And here")]))).await;
    core.hear::<ToolCompleted>(|event| event.turn_id == running.id).await;
    assert_eq!(waiting(&core.call::<composer::Get>(input.clone()).await).0, ["And here"]);
    assert_eq!(core.said(thread).await.len(), 2);
    core.stop_turn(&running).await;
    // It never read that one, which is said once, in the next turn.
    core.queue(&input, &[]).await;
    let said: Vec<_> = core.messages(thread).await.into_iter().filter(|said| said.head.role == Role::User).collect();
    assert_eq!((said.len(), &*words(&said[2].parts)), (3, "And here"));
    assert_ne!(said[2].head.turn_id, running.id);
    core.stop().await;
}

#[tokio::test]
async fn what_is_written_while_the_agent_answers_comes_after_its_answer() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let running = core.prompt(thread, "[tool:1]\n/slow 150\nThe notes go out now, and the sale needs no post.").await;
    core.hear::<ToolCompleted>(|event| event.turn_id == running.id).await;
    let asked = written("", json!([item("a", "And that branch?")]));
    let kept = put(&core.client, &key(Section::Inputs, thread), 0, asked).await;
    assert_eq!(waiting(&kept).0, ["And that branch?"], "nobody read it");
    assert_eq!(core.finished(running.id).await.status, TurnStatus::Done);
    core.next_finished().await;
    let messages = core.messages(thread).await;
    let said: Vec<_> = messages.iter().map(|said| (said.head.role, said.head.turn_id == running.id)).collect();
    assert_eq!(said, [(Role::User, true), (Role::Assistant, true), (Role::User, false), (Role::Assistant, false)]);
    assert!(words(&messages[1].parts).ends_with("no post."), "{}", words(&messages[1].parts));
    core.stop().await;
}

#[tokio::test]
async fn what_waits_is_for_what_was_chosen_as_it_was_written() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let input = key(Section::Inputs, thread.id);
    let other = core.ask::<accounts::Add>(json!({ "providerId": "echo", "label": "Other" })).await.id;
    let running = core.prompt(thread.id, "[permission][tool:1] done").await;
    let asked = core.hear::<permissions::Requested>(|_| true).await.0;
    put(&core.client, &input, 0, written("", json!([item("a", "One")]))).await;
    for account in [other, thread.account_id] {
        core.change(thread.id, json!({ "accountId": account })).await;
    }
    core.allow(asked.id).await;
    core.finished(running.id).await;
    let left = core.queue(&input, &[]).await.revision;
    let one = core.next_finished().await;
    let of = core.messages(thread.id).await.into_iter().rfind(|said| said.head.role == Role::User).unwrap();
    assert_eq!((of.head.turn_id, &*words(&of.parts)), (one.id, "One"), "what was chosen since is for the next turn");

    // It goes where it was written for, and only the permissions are those of now.
    let running = core.busy(thread.id).await;
    let mut kept = put(&core.client, &input, left, written("", json!([item("b", "Two")]))).await;
    core.change(thread.id, json!({ "accountId": other, "permissionMode": "acceptEdits" })).await;
    let queued = &mut kept.value.as_mut().unwrap().input.queued;
    queued.push(serde_json::from_value(item("c", "Three")).unwrap());
    put(&core.client, &input, kept.revision, json!(kept.value)).await;
    core.stop_turn(&running).await;
    let [two, three] = [core.next_finished().await, core.next_finished().await].map(|turn| turn.execution);
    assert_eq!([two.account_id, three.account_id], [thread.account_id, other]);
    assert_eq!([two.permission_mode, three.permission_mode], [PermissionMode::AcceptEdits; 2]);
    let row = core.row(thread.id).await;
    assert_eq!((row.account_id, row.permission_mode), (other, PermissionMode::AcceptEdits));
    // Each account goes on with a session of its own.
    assert_ne!(two.session_generation, three.session_generation);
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
    assert_eq!(core.row(thread).await.snoozed_until, until);

    // Archived, then deleted: nothing leaves, then or when it is back.
    let running = core.busy(thread).await;
    put(&core.client, &input, seen, written("", json!([item("b", "Two")]))).await;
    let archive = |archived| json!({ "threadId": thread, "archived": archived });
    core.ask::<threads::Archive>(archive(true)).await;
    core.finished(running.id).await;
    let kept = core.call::<composer::Get>(input.clone()).await;
    assert_eq!(waiting(&kept), (vec!["Two"], None));
    assert!(kept.value.unwrap().input.paused);
    // Nor does what a device that had not seen it writes there.
    let two = written("", json!([item("b", "Two")]));
    let held = put(&core.client, &input, kept.revision, two.clone()).await;
    assert!(waiting(&held).1.is_some_and(|why| why.starts_with("This conversation is archived")), "{held:?}");
    core.ask::<threads::Archive>(archive(false)).await;
    core.call::<threads::Remove>(ThreadParams { thread_id: thread }).await;
    put(&core.client, &input, held.revision, two.clone()).await;
    core.call::<api::trash::Restore>(ThreadParams { thread_id: thread }).await;
    let kept = core.call::<composer::Get>(input.clone()).await;
    assert_eq!(waiting(&kept), (vec!["Two"], None));
    assert!(kept.value.unwrap().input.paused);
    assert_eq!(core.said(thread).await.len(), 3);

    // It waits for the plan, which a person who goes back does not.
    core.subscribe(thread).await;
    core.turn(thread, "/limit 3600000").await;
    let kept = put(&core.client, &input, kept.revision, two).await;
    assert!(!kept.value.unwrap().input.paused);
    let first = core.messages(thread).await[0].head.id;
    let back = json!({ "threadId": thread, "messageId": first });
    core.ask::<branches::Rewind>(back).await;
    assert!(core.call::<composer::Get>(input).await.value.unwrap().input.paused);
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
    let told = core.ask::<composer::Enqueue>(asked.clone()).await;
    assert_eq!(told.status, Standing::Queued);
    assert!(folder.holding("Secret plan").is_empty(), "nothing of it is written");
    core.stop_turn(&running).await;
    core.next_finished().await;
    assert_eq!(core.ask::<composer::Enqueue>(asked).await.turn_id, told.turn_id);

    let child = spawn(&core, thread.id, "A short answer").await;
    core.hear::<turns::Finished>(|event| event.0.thread_id == child).await;
    core.ask::<threads::Archive>(json!({ "threadId": child, "onlyIfIdle": true })).await;
    let asked = json!({ "threadId": child, "prompt": "One more thing", "clientRequestId": "five" });
    assert_eq!(core.ask::<composer::Enqueue>(asked).await.status, Standing::Sent);
    assert!(!core.row(child).await.archived, "it is brought back");
    core.stop().await;
}

/// A terminal chooses nothing, and neither does whoever types in the box above it.
#[tokio::test]
async fn a_prompt_of_a_terminal_runs_on_what_its_conversation_is_on() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let input = key(Section::Inputs, thread.id);
    let running = core.busy(thread.id).await;
    core.queue_up(thread.id, "Later").await;
    let Record { revision, value, .. } = core.call::<composer::Get>(input.clone()).await;
    let mut value = json!(value);
    value["input"]["text"] = json!("A letter");
    put(&core.client, &input, revision, value).await;
    core.change(thread.id, json!({ "effort": "low" })).await;
    core.stop_turn(&running).await;
    let turn = core.next_end(thread.id).await;
    assert_eq!((turn.status, turn.execution.effort.as_deref()), (TurnStatus::Done, Some("low")));
    core.stop().await;
}
