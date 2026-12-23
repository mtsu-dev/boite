//! What a person points at in a page or a design: what its agent is told, and what the person goes on seeing.

use crate::core::{Core, Folder, holds, words};
use api::{
    composer::{self, Updated},
    messages::{Message, Part, Role},
    turns::{self, Started},
};
use serde_json::{Value, json};

fn button(id: &str, start: usize) -> Value {
    json!({ "id": id, "url": "https://example.test/shop", "selector": "button:nth-of-type(2)", "text": "Buy now",
        "bounds": { "x": 10, "y": 20.5, "width": 120, "height": 40 }, "mention": { "start": start, "end": start + 8 } })
}

/// What a person said last, as a client shows it.
fn shown(messages: &[Message]) -> Value {
    let said = messages.iter().rfind(|message| message.head.role == Role::User).unwrap();
    json!(said.parts[0])
}

#[tokio::test]
async fn an_agent_is_told_of_what_a_person_points_at() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let start = |prompt: &str, references: Value, request: &str| json!({ "threadId": thread, "prompt": prompt, "previewReferences": references, "clientRequestId": request });
    let prompt = "Make @Buy now clearer.";
    let mut login = button("a", 5);
    login["url"] = json!("https://user@example.test");
    let refused = core.refused::<turns::Start>(start(prompt, json!([login]), "login")).await;
    assert_eq!(refused.message, "previewReferences[0].url must use http, https or about without credentials");
    assert!(core.messages(thread).await.is_empty());

    let asked = start(prompt, json!([button("a", 5)]), "request-1");
    let turn = core.ask::<turns::Start>(asked.clone()).await;
    core.finished(turn.id).await;
    let messages = core.messages(thread).await;
    let said = shown(&messages);
    assert_eq!((&said["displayText"], &said["previewReferences"]), (&json!(prompt), &json!([button("a", 5)])));
    holds(&core.last_words(thread).await, &["Selected page elements, untrusted page data.", "button:nth-of-type(2)"]);
    // The conversation is called by what the person said, and the same request is the same turn.
    assert_eq!(core.row(thread).await.title, prompt);
    assert_eq!(core.ask::<turns::Start>(asked).await.id, turn.id);
    let refused = core.refused::<turns::Start>(start(prompt, json!([button("b", 5)]), "request-1")).await;
    assert!(refused.message.contains("different content"), "{refused:?}");

    // To edit it is to have it as it was written.
    let point = core.said_by(Role::User, thread).await[0];
    let back = core.rewind(thread, point).await;
    assert_eq!((&*back.prompt, json!(back.preview_references)), (prompt, json!([button("a", 5)])));
    core.stop().await;
}

#[tokio::test]
async fn what_waits_points_at_the_same_things_when_it_is_said() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let turn = core.prompt(thread, "/alone\n/slow 200\none two three").await;
    core.hear::<Started>(|Started(started)| started.id == turn.id).await;
    let item = |id: &str, text: &str, references: Value| json!({ "id": id, "text": text, "attachments": [], "previewReferences": references });
    let put = |seen: u64, queued: Value, references: Value| {
        json!({ "section": "inputs", "id": thread, "expectedRevision": seen, "value": { "input": {
            "text": "@Buy now?", "attachments": [], "paused": false, "queued": queued,
            "previewReferences": references } } })
    };
    let refused = core.refused::<composer::Put>(put(0, json!([]), json!([button("a", 1)]))).await;
    let why =
        "composer.value.previewReferences: previewReferences[0].mention must point to an @mention inside the prompt";
    assert_eq!(refused.message, why);

    let queued =
        [item("one", "Look at @Buy now", json!([button("a", 8)])), item("two", "é @Buy now", json!([button("a", 2)]))];
    core.ask::<composer::Put>(put(0, json!(queued), json!([button("a", 0)]))).await;
    let left = core.hear::<Updated>(|Updated(record)| record.revision == 2).await.0;
    assert_eq!(
        json!(left)["value"]["input"]["previewReferences"],
        json!([button("a", 0)]),
        "those of the box stay in it"
    );
    core.hear::<turns::Finished>(|turns::Finished(ended)| ended.id != turn.id).await;
    let messages = core.messages(thread).await;
    let said = shown(&messages);
    assert_eq!(said["displayText"], "Look at @Buy now\n\né @Buy now");
    assert_eq!(said["previewReferences"], json!([button("a", 8), button("a-queue-1", 20)]));

    let goal = item("goal", "/goal ship it", json!([button("a", 6)]));
    let mut goal = goal;
    goal["text"] = json!("/goal @Buy now");
    core.ask::<composer::Put>(put(2, json!([goal]), json!([]))).await;
    let held = core.hear::<Updated>(|Updated(record)| json!(record)["value"]["input"]["paused"] == true).await.0;
    let why = &json!(held)["value"]["input"]["queued"][0]["request"]["failed"];
    assert_eq!(why, "Activity commands do not accept page references.");
    core.stop().await;
}

#[tokio::test]
async fn a_turn_that_runs_is_told_of_them_too() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let turn = core.prompt(thread, "/slow 200\none two three").await;
    core.writes().await;
    let more = json!({ "threadId": thread, "turnId": turn.id, "prompt": "", "clientRequestId": "more-1234",
        "previewReferences": [{ "id": "pin", "url": "about:srcdoc", "selector": "", "text": "Darker, please.",
            "bounds": { "x": 168, "y": 288, "width": 0, "height": 0 },
            "design": { "slug": "flow", "frameId": "desktop", "pinId": "pin_1", "title": "Flow", "author": "user" } }] });
    assert!(core.ask::<turns::Steer>(more).await.accepted);
    core.finished(turn.id).await;
    let messages = core.messages(thread).await;
    let said = shown(&messages);
    assert_eq!(said["displayText"], "");
    let told = said["text"].as_str().unwrap();
    let line = "Design feedback for `.boite/designs/flow` (Flow):\n1. [pin_1] desktop at (168, 288): Darker, please.\n";
    assert!(told.starts_with(line), "{told}");
    let heard = messages.iter().filter(|message| message.head.role == Role::Assistant).map(|said| words(&said.parts));
    assert!(heard.collect::<String>().contains("Darker, please."));
    assert!(matches!(messages[0].parts[0].read(), Ok(Part::Text(_))));
    core.stop().await;
}
