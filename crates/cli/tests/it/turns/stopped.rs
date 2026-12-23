//! What a person said in a turn that they stopped.

use crate::core::{Core, Folder, holds};
use serde_json::json;

const TOLD: &str = "[Earlier interrupted user message]";

#[tokio::test]
async fn the_next_prompt_tells_again_what_was_stopped_until_one_is_answered() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.turn(thread, "Earlier request").await;
    for more in ["Also keep the keyboard", "Use violet accents"] {
        let turn = core.prompt(thread, "/slow 60000\nfar away").await;
        core.writes().await;
        core.steer(&turn, more).await;
        core.stop_turn(&turn).await;
    }

    // It is in the journal, where another core finds it, and a command of the agent stays as it is.
    core.stop().await;
    let mut core = Core::reopen(&folder, thread).await;
    let command = core.answer(thread, "/think of nothing").await;
    assert!(!command.contains(TOLD), "{command}");
    let answer = core.answer(thread, "Go on").await;
    holds(&answer, &["Earlier user messages were interrupted", "\nCurrent user request:\nGo on"]);
    let at = |text: &str| answer.find(text).unwrap_or_else(|| panic!("{text:?} is not in:\n{answer}"));
    assert!(at("Also keep the keyboard") < at("Use violet accents") && !answer.contains("Earlier request"));
    assert_eq!(answer.matches(TOLD).count(), 2, "what was only for the test agent is none of them:\n{answer}");
    assert_eq!(core.said(thread).await.last().unwrap(), "Go on", "the page shows what was typed");
    assert_eq!(core.answer(thread, "And then").await, "And then");
    core.stop().await;
}

#[tokio::test]
async fn files_of_a_stopped_message_go_with_the_next_one() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.turn(thread, "Earlier request").await;
    let file = |name: &str| json!({ "kind": "file", "mimeType": "text/plain", "data": "YnJpZWY=", "name": name });
    let turn = core.prompt(thread, "/slow 60000\nfar away").await;
    core.writes().await;
    let more = json!({ "threadId": thread, "turnId": turn.id, "prompt": "Read this", "clientRequestId": "more",
        "attachments": [file("brief.txt")] });
    assert!(core.ask::<api::turns::Steer>(more).await.accepted);
    core.stop_turn(&turn).await;
    let answer = core.answer(thread, "Go on").await;
    let path = answer.split("[File: brief.txt, at ").nth(1).and_then(|rest| rest.split(']').next()).unwrap();
    assert_eq!(std::fs::read_to_string(path).unwrap(), "brief");
    core.stop().await;
}
