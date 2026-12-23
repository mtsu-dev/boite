//! What becomes of a session: when its process or its core ends, and when it is lost or goes back.

use super::{pause, scene, start, told};
use crate::{core::words, stage::Say};
use api::{
    branches::Memory,
    messages::{Delta, Role},
    questions, threads,
    turns::TurnStatus,
};
use serde_json::json;
use std::path::PathBuf;

#[tokio::test]
async fn a_turn_outlives_its_core() {
    let which = json!({ "questions": [{ "question": "Which one?", "header": "One", "multiSelect": false,
        "options": [{ "label": "Red", "description": "Warm" }, { "label": "Blue", "description": "Cold" }] }] });
    let script = [
        vec![Say::Text("A question."), Say::Call("AskUserQuestion", which)],
        vec![Say::Text("one two "), pause(), Say::Text("three four "), pause(), pause(), Say::Text("five six")],
    ];
    let Some(mut scene) = scene(script).await else { return };
    let turn = scene.core.prompt(scene.thread.id, "ask me").await;
    let asked = scene.core.hear::<questions::Asked>(|_| true).await.0;
    scene.core.crash().await;

    scene.core = start(&scene.folder, &scene.stage).await;
    scene.core.subscribe(scene.thread.id).await;
    scene.reply(&asked, &["1"], None).await;
    scene.core.hear::<Delta>(|delta| delta.text.contains("four")).await;
    scene.core.crash().await;

    scene.core = start(&scene.folder, &scene.stage).await;
    let turn = scene.core.finished_since(&turn).await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
    let messages = scene.core.messages(scene.thread.id).await;
    assert_eq!(messages.len(), 2);
    assert_eq!(words(&messages[1].parts), "A question.one two three four five six", "every word, once");
    assert_eq!(scene.calls().await.len(), 1);
    assert!(told(&scene.stage.asked()[1]).contains("Red"));
    scene.core.stop().await;
}

#[tokio::test]
async fn another_process_knows_the_conversation() {
    let script = [vec![Say::Text("Nice to meet you.")], vec![Say::Text("You are Ada.")]];
    let Some(mut scene) = scene(script).await else { return };
    let first = scene.said("My name is Ada").await.usage.unwrap();
    scene.core.stop().await;
    scene.core = start(&scene.folder, &scene.stage).await;
    scene.core.subscribe(scene.thread.id).await;
    let turn = scene.said("Who am I?").await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
    let told = told(&scene.stage.asked()[1]);
    assert!(told.contains("My name is Ada") && told.contains("Nice to meet you."), "{told}");
    assert_eq!(turn.usage.unwrap().cost_usd_equivalent, first.cost_usd_equivalent, "each turn has its own cost");
    scene.core.stop().await;
}

#[tokio::test]
async fn an_incognito_conversation_is_written_nowhere() {
    let script = ["Nice to meet you.", "You are Ada."].map(|text| vec![Say::Text(text)]);
    let Some(mut scene) = scene(script).await else { return };
    scene.thread = scene.core.incognito("claude").await;
    for prompt in ["My name is Ada", "Who am I?"] {
        assert_eq!(scene.said(prompt).await.error, None);
    }
    // One process for both, although none stays after a turn by default: only this one knows the conversation.
    assert_eq!(told(&scene.stage.asked()[1]).matches("My name is Ada").count(), 1);
    // Nor by the agent while it goes on, which it could leave behind if it is ended.
    let mut held = scene.folder.holding("My name is Ada");
    held.retain(|file| file.components().any(|part| part.as_os_str() == ".claude"));
    assert_eq!(held, [""; 0].map(PathBuf::from));
    let gone = threads::ThreadParams { thread_id: scene.thread.id };
    scene.core.call::<threads::Remove>(gone).await;
    scene.core.stop().await;
    assert_eq!(scene.folder.holding("My name is Ada"), [""; 0].map(PathBuf::from));
}

#[tokio::test]
async fn a_conversation_it_lost_is_told_to_it_again() {
    let script = ["Nice to meet you.", "You are Ada."].map(|text| vec![Say::Text(text)]);
    let Some(mut scene) = scene(script).await else { return };
    scene.said("My name is Ada").await;
    scene.core.stop().await;
    scene.folder.lose("00000000-0000-4000-8000-000000000000");
    scene.core = start(&scene.folder, &scene.stage).await;
    scene.core.subscribe(scene.thread.id).await;
    let turn = scene.said("Who am I?").await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
    let told = told(&scene.stage.asked()[1]);
    assert!(told.contains("My name is Ada") && told.contains("Nice to meet you."), "{told}");
    scene.core.stop().await;
}

#[tokio::test]
async fn a_prompt_said_anew_goes_to_the_session_as_it_was() {
    let script = ["Apricot noted.", "Blueberry noted.", "Cherry noted."].map(|text| vec![Say::Text(text)]);
    let Some(mut scene) = scene(script).await else { return };
    scene.said("Buy an apricot").await;
    scene.said("Buy a blueberry").await;
    let prompts = scene.core.said_by(Role::User, scene.thread.id).await;
    let back = scene.core.rewind(scene.thread.id, prompts[1]).await;
    assert_eq!(back.session, Memory::Native);
    let turn = scene.said("Buy a cherry").await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
    let told = told(&scene.stage.asked()[2]).to_lowercase();
    assert!(told.contains("apricot noted") && told.contains("buy a cherry"), "{told}");
    assert!(!told.contains("blueberry"), "{told}");
    scene.core.stop().await;
}
