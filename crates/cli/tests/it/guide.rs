//! What Boite says to an agent of its own: once a session, or at every prompt.

use crate::{
    brain,
    core::{Core, Folder},
    mochis::{born, born_beside},
    team::alone,
};
use api::{settings::Instruct, team, threads};
use serde_json::json;

const STYLE: &str = "Work silently: write nothing before or between tool calls, the chat folds it away. At most one \
                     line when a long job passes a milestone. Final reply: the result first, plain, concise and \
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

/// A mochi works every day: what it may not have takes no room in what it reads until somebody speaks of it.
#[tokio::test]
async fn a_mochi_without_subagents_reads_of_them_once_somebody_speaks_of_them() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    core.keep_agents().await;
    let [first, second] = [born(&mut core, &folder, "Pixel").await.1, born(&mut core, &folder, "Ink").await.1];
    core.turn(first, "Look at the printer").await;
    assert!(brain::told(&folder, first).contains("Boite subagents"));
    core.stop().await;

    let mut core = Core::start(&folder).await;
    for (thread, prompt, is_told) in [(first, "Look at it", false), (second, "Give it to a subagent", true)] {
        let config = json!({ "enabled": false, "paused": false, "profiles": [] });
        core.ask::<team::Configure>(json!({ "threadId": thread, "config": config })).await;
        core.turn(thread, prompt).await;
        assert_eq!(brain::told(&folder, thread).contains("Boite subagents"), is_told, "{prompt}");
    }
}

/// An agent that takes it with a prompt has it in its session: only what changed comes again.
#[cfg(unix)]
#[tokio::test]
async fn a_part_of_the_guide_that_changed_comes_alone() {
    let mut scene = crate::acp::fakes::Scene::open().await;
    for (prompt, incidents, told) in
        [("Task one", false, (true, false)), ("Task two", true, (false, true)), ("Task three", true, (false, false))]
    {
        scene.core.set(json!({ "incidents": incidents })).await;
        scene.core.turn(scene.thread, prompt).await;
        let heard = scene.heard();
        let said = heard.iter().find(|line| line.contains("session/prompt") && line.contains(prompt)).unwrap();
        assert_eq!((said.contains("You run in Boite"), said.contains("boite incidents")), told, "{prompt}");
    }
    scene.core.stop().await;
}

/// One that sums up on `/compact` does not say that its session is shorter now.
#[cfg(unix)]
#[tokio::test]
async fn an_agent_that_was_asked_to_compact_is_told_all_again() {
    let mut scene = crate::acp::fakes::Scene::open().await;
    std::fs::write(scene.folder.path().join("bin/fake.compacts"), "").unwrap();
    let other = scene.core.row(scene.thread).await;
    let mochi = born_beside(&mut scene.core, &other, "Pixel").await.1;
    for (thread, known) in [(scene.thread, "You run in Boite"), (mochi, "Watch the printer.")] {
        for prompt in ["Task one", "Task two"] {
            scene.core.turn(thread, &format!("{prompt} of {thread}")).await;
        }
        let turn = scene.core.ask::<threads::Compact>(json!({ "threadId": thread })).await;
        scene.core.done(turn.id).await;
        scene.core.turn(thread, &format!("Task three of {thread}")).await;
        let heard = scene.heard();
        for (prompt, is_told) in [("Task two", false), ("Task three", true)] {
            let prompt = format!("{prompt} of {thread}");
            let said = heard.iter().find(|line| line.contains("session/prompt") && line.contains(&prompt)).unwrap();
            assert_eq!(said.contains(known), is_told, "{prompt}");
        }
    }
    scene.core.stop().await;
}
