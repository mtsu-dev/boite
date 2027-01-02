//! What a client gets of a conversation: as much of it as it asked for, and nothing that it holds already.

use crate::core::{Core, Folder, PIXEL};
use api::{
    ThreadId, code,
    messages::{self, Attachment, Channel, Channels, Find, FindParams, PartChanged, Prompts, ToolParams, ToolPart},
    threads::{self, Get, SubscribeParams, ThreadParams},
    turns,
};
use client::{Client, Events};
use serde_json::{Value, json};

impl Core {
    /// A conversation as it is answered to a client that asks this of it.
    async fn read(&self, thread: ThreadId, mut asked: Value) -> Value {
        asked["threadId"] = json!(thread);
        serde_json::from_str(self.ask::<Get>(asked).await.text()).unwrap()
    }
}

/// The parts of the last message of a page.
fn last(page: &Value) -> &Vec<Value> {
    page["messages"].as_array().unwrap().last().unwrap()["parts"].as_array().unwrap()
}

/// A client that has only the end of a conversation shows where each prompt of it is.
#[tokio::test]
async fn every_prompt_is_known_by_its_start() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    core.turn(id, "The first\n\n  one").await;
    core.turn(id, &"long ".repeat(100)).await;
    core.turn(id, "The last one").await;
    let page = core.read(id, json!({ "limit": 1 })).await;
    let prompts = core.call::<Prompts>(ThreadParams { thread_id: id }).await.prompts;
    let said: Vec<_> = prompts.iter().map(|prompt| &*prompt.text).collect();
    assert_eq!(said, ["The first one", &"long ".repeat(32), "The last one"]);
    assert!(page["messages"].as_array().unwrap().iter().all(|message| message["id"] != json!(prompts[0].id)));
    core.stop().await;
}

/// What a client looks for is found in all of a conversation, by the words that a page shows.
#[tokio::test]
async fn a_word_is_found_in_all_of_a_conversation() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    core.turn(id, "/think of zebras\nThe **Cr\u{e8}me** br\u{fb}l\u{e9}e, an \u{152}uvre").await;
    for round in 0..3 {
        core.turn(id, &format!("round {round}")).await;
    }
    let find = async |query: &str| {
        let found = core.call::<Find>(FindParams { thread_id: id, query: query.into(), before: None }).await;
        assert_eq!(found.before, None);
        let messages = found.messages.iter().map(|message| serde_json::from_str(message.text()).unwrap());
        (found.offsets, messages.collect::<Vec<Value>>())
    };
    let (offsets, messages) = find("creme brulee, oeuvre").await;
    assert_eq!(offsets, [0, 1]);
    assert_eq!(messages[0]["role"], "user");
    // The reasoning of the answer says nothing, and the text that follows it keeps its place.
    let page = json!({ "messages": messages });
    let parts = last(&page);
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0], json!({ "type": "thinking", "text": "" }));
    assert!(parts[1]["text"].as_str().unwrap().contains("**Cr"));
    assert_eq!(find("zebras").await.0, [0]);
    assert_eq!(find("round 1").await.0, [4, 5]);
    assert_eq!(find("  ").await.0, [0; 0]);
    assert_eq!(find("nowhere").await.0, [0; 0]);
    // A long conversation is read in several answers.
    let long = "word ".repeat(60_000);
    for _ in 0..2 {
        core.turn(id, &long).await;
    }
    let (mut before, mut offsets) = (None, vec![]);
    loop {
        let found = core.call::<Find>(FindParams { thread_id: id, query: "word".into(), before }).await;
        offsets.extend(found.offsets);
        before = found.before;
        if before.is_none() {
            break;
        }
    }
    assert_eq!(offsets, [11, 10, 9, 8]);
    core.stop().await;
}

#[tokio::test]
async fn a_page_leaves_out_what_its_reader_can_fetch() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    let (output, thought) = ("x".repeat(20_000), "word ".repeat(200));
    let turn = core.turn(id, &format!("/think {thought}\n/tool {output}\nthe end")).await.id;

    let whole = core.read(id, json!({})).await;
    let [thinking, call, text] = &last(&whole)[..] else { panic!("three parts: {whole}") };
    assert_eq!((&call["output"], &call["outputDeferred"]), (&json!(output), &Value::Null));
    assert_eq!(thinking["text"].as_str().unwrap().trim(), thought.trim());

    // Each option by itself, and what it changes.
    let page = async |asked: Value| last(&core.read(id, asked).await).clone();
    let tools = page(json!({ "compactTools": true })).await;
    assert_eq!((&tools[1]["output"], &tools[1]["outputDeferred"], &tools[0]), (&json!(""), &json!(true), thinking));
    let thoughts = page(json!({ "compactThinking": true })).await;
    assert_eq!((&thoughts[0]["textDeferred"], &thoughts[1], &thoughts[2]), (&json!(true), call, text));
    assert!(thoughts[0]["text"].as_str().unwrap().len() <= 200);
    let none = page(json!({ "omitThinking": true })).await;
    let long = thinking["text"].as_str().unwrap().len();
    assert_eq!((&none[0]["text"], &none[0]["omitted"]), (&json!(""), &json!(long)));
    assert_eq!(page(json!({ "omitTools": true })).await, [thinking.clone(), text.clone()]);
    assert_eq!(page(json!({ "omitTools": "running", "compactTools": false })).await, *last(&whole));

    // What it left out, whole. An export of the changes alone gets none of a log.
    let message_id = serde_json::from_value(whole["messages"][1]["id"].clone()).unwrap();
    let tool_id = call["toolId"].as_str().unwrap().to_string();
    let fetch = async |diffs_only| {
        let asked = ToolParams { thread_id: id, message_id, tool_id: tool_id.clone(), diffs_only };
        serde_json::from_str::<Value>(core.call::<ToolPart>(asked).await.part.text()).unwrap()
    };
    assert_eq!(fetch(false).await["output"], json!(output));
    assert_eq!((&fetch(true).await["output"], &fetch(true).await["status"]), (&Value::Null, &json!("done")));

    let wrong = core.misread::<messages::List>(json!({ "threadId": id, "compactThinking": "yes" })).await;
    let said = json!({ "field": "compactThinking", "expected": "a boolean" });
    assert_eq!((wrong.code, wrong.data), (code::INVALID_PARAMS, Some(said)));
    let wrong = core.misread::<Get>(json!({ "threadId": id, "omitTools": "some" })).await;
    assert_eq!((wrong.code, wrong.data.unwrap()["field"].take()), (code::INVALID_PARAMS, json!("omitTools")));
    assert_eq!(turn, serde_json::from_value(whole["messages"][1]["turnId"].clone()).unwrap());
    core.stop().await;
}

#[tokio::test]
async fn a_file_is_sent_to_those_who_want_its_bytes() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    let notes = Attachment {
        kind: messages::Kind::File,
        mime_type: "text/plain".into(),
        data: "bm90ZXM=".into(),
        name: Some("notes.txt".into()),
    };
    let pixel =
        Attachment { kind: messages::Kind::Image, mime_type: "image/png".into(), data: PIXEL.into(), name: None };
    let sent = json!({ "threadId": id, "prompt": "look", "attachments": [notes, pixel] });
    let turn = core.ask::<turns::Start>(sent).await;
    core.finished(turn.id).await;

    let first = |page: Value| page["messages"][0]["parts"].as_array().unwrap().clone();
    let whole = first(core.read(id, json!({})).await);
    assert_eq!((&whole[1]["data"], &whole[2]["data"]), (&json!("bm90ZXM="), &json!(PIXEL)));
    assert_eq!(whole[1]["dataDeferred"], Value::Null);
    let light = first(core.read(id, json!({ "compactFiles": true, "compactImages": true })).await);
    assert_eq!(
        (&light[1]["data"], &light[1]["dataDeferred"], &light[1]["bytes"]),
        (&json!(""), &json!(true), &json!(5))
    );
    assert_eq!((&light[2]["data"], &light[2]["width"], &light[2]["height"]), (&json!(""), &json!(1), &json!(1)));
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_that_a_client_holds_is_not_sent_again() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    for prompt in ["one", "two", "three"] {
        core.turn(id, prompt).await;
    }
    let ids = |page: &Value| -> Vec<Value> {
        page["messages"].as_array().unwrap().iter().map(|message| message["id"].clone()).collect()
    };
    let known = core.read(id, json!({ "sync": true })).await;
    let (held, all) = (known["messagesSync"].clone(), ids(&known));
    assert_eq!((&held["from"], &held["prefix"]["first"], &held["prefix"]["count"]), (&all[5], &all[0], &json!(5)));

    // It has all of it.
    let again = async |core: &Core, held: &Value| core.read(id, json!({ "after": held["from"], "sync": held })).await;
    let same = again(&core, &held).await;
    assert_eq!((&same["messagesUnchanged"], ids(&same).len()), (&json!(true), 0));
    assert_eq!((&same["messagesFrom"], &same["messagesSync"]), (&held["from"], &held));

    // Something was said since: only that comes, after what it holds.
    core.turn(id, "four").await;
    let more = again(&core, &held).await;
    assert_eq!(
        (&more["messagesUnchanged"], &more["messagesFrom"], &more["messagesBefore"]),
        (&Value::Null, &all[5], &Value::Null)
    );
    assert_eq!((ids(&more).len(), &ids(&more)[0]), (3, &all[5]));
    assert_eq!(more["messagesSync"]["prefix"]["count"], json!(7), "the proof goes on from the one it had");

    // What it shows of the messages before is not what they are: it gets a page again.
    let mut other = held.clone();
    other["prefix"]["hash"] = json!("A".repeat(43));
    let page = again(&core, &other).await;
    assert_eq!((&page["messagesFrom"], ids(&page).len()), (&Value::Null, 8));
    // With its cards open, it does not hold what a page of closed ones has.
    let light = core.read(id, json!({ "after": held["from"], "sync": held, "compactTools": true })).await;
    assert_eq!(light["messagesUnchanged"], Value::Null);

    let wrong = core.misread::<Get>(json!({ "threadId": id, "sync": { "from": "x", "hash": "no" } })).await;
    assert_eq!((wrong.code, wrong.data.unwrap()["field"].take()), (code::INVALID_PARAMS, json!("sync.hash")));
    core.stop().await;
}

/// The next part of a call that this client hears of.
async fn next_call((client, events): &mut (Client, Events)) -> Value {
    let _ = client;
    loop {
        let told = events.next().await.expect("the core still runs");
        let part =
            told.is::<PartChanged>().then(|| serde_json::from_str::<Value>(told.text()).unwrap()["part"].clone());
        if let Some(part) = part.filter(|part| part["type"] == "tool") {
            return part;
        }
    }
}

#[tokio::test]
async fn a_client_hears_only_the_channels_it_takes() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    let [mut words, mut calls, mut late] = [core.another().await, core.another().await, core.another().await];
    let listen = async |client: &Client, channels: Option<Vec<Channel>>| {
        let asked = SubscribeParams { thread_id: id, channels: channels.map(Channels) };
        client.call::<threads::Subscribe>(&asked).await.unwrap();
    };
    listen(&words.0, Some(vec![Channel::Text])).await;
    listen(&calls.0, Some(vec![Channel::Text, Channel::Tools])).await;
    listen(&late.0, Some(vec![Channel::Text])).await;
    let turn = core.prompt(id, "/build 1500\nthe end").await;

    // The start of the command, without what it prints from then on.
    let bare = next_call(&mut calls).await;
    assert_eq!((&bare["status"], &bare["output"]), (&json!("running"), &Value::Null));
    core.hear::<PartChanged>(|told| told.part.text().contains("crate-3")).await;
    // Somebody opens the card: what was printed until now comes at once.
    listen(&late.0, None).await;
    let shown = next_call(&mut late).await;
    assert!(shown["output"].as_str().unwrap().contains("crate-2"), "{shown}");

    core.done(turn.id).await;
    // How it ended is for all of them.
    for (client, prints) in [(&mut words, false), (&mut calls, false), (&mut late, true)] {
        let mut ended = next_call(client).await;
        // One that hears of calls is told once that this one prints, never what.
        while ended["status"] == "running" {
            assert!(prints || (ended["output"] == "" && ended["outputDeferred"] == true), "{ended}");
            ended = next_call(client).await;
        }
        assert_eq!(ended["status"], json!("done"), "{ended}");
    }
    let wrong = core.misread::<threads::Subscribe>(json!({ "threadId": id, "channels": ["sound"] })).await;
    assert_eq!(wrong.code, code::INVALID_PARAMS);
    core.stop().await;
}

#[tokio::test]
async fn whoever_comes_back_begins_at_the_first_answer_they_missed() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    core.unsubscribe(id).await;
    // A program that follows it for a plugin is no person.
    let (plugin, _, _heard) = Client::connect(&core.url, &core.token, "plugin").await.unwrap();
    plugin.call::<threads::Subscribe>(&SubscribeParams { thread_id: id, channels: None }).await.unwrap();
    let row = async |core: &Core| core.read(id, json!({})).await;
    core.turn(id, "first").await;
    let missed = row(&core).await;
    assert_eq!((&missed["unread"], &missed["firstUnreadMessageId"]), (&json!(true), &missed["messages"][1]["id"]));
    // It stays there for as long as nobody reads.
    core.turn(id, "second").await;
    assert_eq!(row(&core).await["firstUnreadMessageId"], missed["messages"][1]["id"]);

    let opened = core.read(id, json!({ "open": { "markRead": true } })).await;
    assert_eq!((&opened["unread"], &opened["firstUnreadMessageId"]), (&json!(false), &Value::Null));
    // A person who watches has seen it.
    core.turn(id, "third").await;
    let seen = row(&core).await;
    assert_eq!((&seen["unread"], &seen["firstUnreadMessageId"]), (&json!(false), &Value::Null));
    core.stop().await;
}
