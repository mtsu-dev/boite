//! Files that go with the answer to a card.

use super::given;
use crate::core::{Core, Folder, PIXEL, words};
use api::{
    messages::{Part, Role},
    questions,
    threads::{self, ThreadParams},
    turns,
};
use serde_json::{Value, json};
use std::fs;

fn image(name: &str) -> Value {
    json!({ "kind": "image", "mimeType": "image/png", "data": PIXEL, "name": name })
}

#[tokio::test]
async fn files_go_with_an_answer() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let turn = core.prompt(thread, "[question]").await;
    let asked = core.hear::<questions::Asked>(|_| true).await.0;
    let answer =
        |files: Value| json!({ "threadId": thread, "questionId": asked.id, "optionIds": [], "attachments": files });
    let broken = json!({ "kind": "image", "mimeType": "image/png", "data": "data:x", "name": "a.png" });
    let refused = core.refused::<questions::Answer>(answer(json!([broken]))).await;
    assert!(refused.message.contains("a.png"), "{refused:?}");

    core.ask::<questions::Answer>(answer(json!([image("screen.png")]))).await;
    let told = json!(core.hear::<questions::Answered>(|_| true).await.answer.unwrap().attachments);
    let card = &told[0];
    assert_eq!((&card["kind"], &card["name"], &card["bytes"]), (&json!("image"), &json!("screen.png"), &json!(70)));
    core.done(turn.id).await;
    // The card lists the file, and only the agent is told where it is.
    let parts = core.parts(thread).await;
    let shown = json!(parts.iter().find(|part| matches!(part, Part::Question { .. })).unwrap());
    assert_eq!((&shown["answer"]["attachments"], shown["answer"].get("text")), (&told, None));
    let said = core.last_words(thread).await;
    assert!(said.contains("Attached files available on this machine."), "{said}");
    let path = given(&said);
    assert_eq!(fs::read(&path).unwrap().len(), 70);

    core.crash().await;
    let core = Core::start(&folder).await;
    assert!(path.exists(), "it is there for as long as the conversation");
    core.call::<threads::Remove>(ThreadParams { thread_id: thread }).await;
    core.stop().await;
}

#[tokio::test]
async fn files_go_with_the_answer_of_a_question_nobody_waits_for() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let first = core.prompt(thread, "Hello.").await;
    core.finished(first.id).await;
    let asked = core.ask::<questions::Ask>(json!({ "threadId": thread, "text": "What does it look like?" })).await;
    let answer = json!({ "threadId": thread, "questionId": asked.question_id, "optionIds": [], "text": "Like this.",
        "attachments": [image("screen.png")] });
    core.ask::<questions::Answer>(answer).await;
    core.hear::<turns::Finished>(|_| true).await;
    let messages = core.messages(thread).await;
    let said = messages.iter().rfind(|said| said.head.role == Role::User).unwrap();
    let said = words(&said.parts);
    assert!(said.starts_with("> What does it look like?\n\nLike this."), "{said}");
    assert_eq!(fs::read(given(&said)).unwrap().len(), 70);
    core.stop().await;
}
