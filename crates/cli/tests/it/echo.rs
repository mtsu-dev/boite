//! The words in brackets that the end-to-end suite says to the test agent.

use crate::core::{Core, Folder, words};
use api::{
    messages::{Part, ToolStatus},
    permissions,
    questions::{self, QuestionAnswer},
    turns::TurnStatus,
};
use serde_json::json;

#[tokio::test]
async fn a_word_in_brackets_does_what_the_suite_expects() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;

    let turn = core.prompt(thread.id, "e2e [tool:1][diff][permission:2] [question] [think]").await;
    for _ in 0..2 {
        let asked = core.hear::<permissions::Requested>(|_| true).await.0;
        assert_eq!((&*asked.tool_name, json!(asked.input)), ("fake_tool", json!({ "echo": true })));
        let answer = json!({ "requestId": asked.id, "decision": "allow" });
        core.call::<permissions::Answer>(serde_json::from_value(answer).unwrap()).await;
    }
    let asked = core.hear::<questions::Asked>(|_| true).await.0;
    let answer = QuestionAnswer { option_ids: vec!["short".into()], ..QuestionAnswer::default() };
    core.call::<questions::Answer>(questions::AnswerParams { thread_id: thread.id, question_id: asked.id, answer })
        .await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);

    let said = core.messages(thread.id).await.pop().unwrap();
    assert_eq!(words(&said.parts), "e2e allowed answered short \n");
    let parts: Vec<_> = said.parts.iter().map(|part| part.read().unwrap()).collect();
    let tools = parts.iter().filter_map(|part| match part {
        Part::Tool(tool) => Some((&*tool.name, tool.status, tool.documents.len())),
        _ => None,
    });
    let done = [("fake_tool", ToolStatus::Done, 0), ("Edit", ToolStatus::Done, 1)];
    assert_eq!(tools.collect::<Vec<_>>(), done);
    assert!(parts.iter().any(|part| matches!(part, Part::Thinking(told) if told.text == "thinking about: e2e")));

    let turn = core.prompt(thread.id, "[error] never said").await;
    let turn = core.finished(turn.id).await;
    assert_eq!((turn.status, turn.error.as_deref()), (TurnStatus::Error, Some("echo error requested")));
    core.stop().await;
}
