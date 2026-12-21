//! The core ends in the middle of something, and another one takes its place.

use crate::core::{Core, Folder};
use api::{messages, questions, turns::TurnStatus};

#[tokio::test]
async fn an_agent_outlives_its_core() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let words = (0..60).map(|word| format!("w{word}")).collect::<Vec<_>>().join(" ");

    let turn = core.prompt(thread.id, &format!("/slow 20\n{words}")).await;
    core.hear::<messages::Delta>(|delta| delta.text.contains("w9 ")).await;
    core.crash().await;

    let mut core = Core::start(&folder).await;
    core.call::<api::threads::Subscribe>(api::threads::ThreadParams { thread_id: thread.id }).await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    assert_eq!(core.last_words(thread.id).await, format!("{words}\n"), "every word, once");
    core.stop().await;
}

#[tokio::test]
async fn a_question_still_waits_after_a_restart() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let turn = core.prompt(thread.id, "/ask still there?").await;
    let asked = core.hear::<questions::Asked>(|_| true).await.0;
    core.crash().await;

    let mut core = Core::start(&folder).await;
    let answer = questions::QuestionAnswer { text: Some("yes".into()), ..Default::default() };
    core.call::<questions::Answer>(questions::AnswerParams { thread_id: thread.id, question_id: asked.id, answer })
        .await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    assert_eq!(core.last_words(thread.id).await, "yes\n");
    core.stop().await;
}
