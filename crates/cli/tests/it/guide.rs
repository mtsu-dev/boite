//! What Boite says to an agent of its own: once a session, or at every prompt.

use crate::core::{Core, Folder};
use api::settings::Instruct;
use serde_json::json;

const STYLE: &str = "Answer style: brief updates. Lead with the result. Keep the final reply plain, concise and \
                     self-contained.";

#[tokio::test]
async fn how_to_answer_comes_ahead_of_every_prompt() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.set(json!({ "shortAnswers": true })).await;
    for prompt in ["One", "Two"] {
        assert_eq!(core.answer(thread, prompt).await, format!("{STYLE}\n\nUser request:\n{prompt}"));
    }
    // In the words of the person, or not at all.
    for (text, ahead) in [("Answer in rhymes.", "Answer in rhymes.\n\nUser request:\n"), ("", "")] {
        core.ask::<Instruct>(json!({ "id": "every.shortAnswers", "text": text })).await;
        assert_eq!(core.answer(thread, "Three").await, format!("{ahead}Three"));
    }
}

#[tokio::test]
async fn an_agent_is_reminded_of_the_commands_that_a_request_is_about() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let workflow = "\nWorkflow commands: boite workflow help.\n";
    let delegate = "\nDelegation commands: boite delegate help.\n";
    // It has just been told of all of them.
    assert_eq!(core.answer(thread, "Run a workflow").await, "Run a workflow");
    for (prompt, reminder) in [
        ("Run a workflow", workflow),
        ("Give it to a subagent", delegate),
        ("Confie-le \u{e0} un sous-agent", delegate),
        ("Look at it", ""),
    ] {
        assert_eq!(core.answer(thread, prompt).await, format!("{prompt}{reminder}"));
    }
}
