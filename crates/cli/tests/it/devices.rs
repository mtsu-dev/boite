//! Who may talk to a core, and for how long.

use crate::core::{Core, Folder};
use api::{
    ThreadId,
    agent::{OwnParams, Where},
    code,
    core::Principal,
    questions::{self, AnswerParams, Ask, AskParams, Asked, QuestionAnswer},
    threads,
    turns::{self, TurnStatus},
};
use client::Client;

/// `printenv` is how the agent shows what it was started with.
#[cfg(unix)]
#[tokio::test]
async fn an_agent_speaks_for_its_conversation_as_long_as_it_lives() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread_id = core.thread(&folder).await.id;
    let turn = core.prompt(thread_id, "/run printenv BOITE_AGENT_TOKEN\n/ask ready?").await;
    let ready = core.hear::<Asked>(|_| true).await.0;
    let token = core.last_words(thread_id).await.trim().to_string();
    let kept = "SELECT count(*) FROM runs WHERE instr(data, ?1)";
    assert_eq!(folder.journal().query_row(kept, [&token], |row| row.get(0)), Ok(0), "the journal has only its hash");

    let (agent, welcome, _) = Client::connect(&core.url, &token, "boite").await.unwrap();
    assert_eq!((welcome.principal, welcome.thread_id), (Principal::Agent, Some(thread_id)));
    assert_eq!(agent.call::<Where>(&OwnParams { thread_id }).await.unwrap().title, "/run printenv BOITE_AGENT_TOKEN");
    let other = agent.call::<Where>(&OwnParams { thread_id: ThreadId::new() }).await;
    assert_eq!(other.unwrap_err().code, code::UNAUTHORIZED);
    let whole = serde_json::from_value(serde_json::json!({ "threadId": thread_id })).unwrap();
    assert_eq!(agent.call::<threads::Get>(&whole).await.unwrap_err().code, code::UNAUTHORIZED);

    core.crash().await;
    let mut core = Core::start(&folder).await;
    let (agent, _, mut events) = Client::connect(&core.url, &token, "boite").await.unwrap();
    let options = vec!["Blue".into(), "Red".into()];
    let aside = AskParams { thread_id, text: "Which one?".into(), options, multiple: false };
    let question_id = agent.call::<Ask>(&aside).await.unwrap().question_id;

    let said = QuestionAnswer { option_ids: vec![], text: Some("yes".into()) };
    core.call::<questions::Answer>(AnswerParams { thread_id, question_id: ready.id, answer: said }).await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    while events.next().await.is_some() {}
    assert!(Client::connect(&core.url, &token, "boite").await.is_err(), "its token went with it");

    let open = core.call::<questions::List>(serde_json::from_str("{}").unwrap()).await;
    assert_eq!(open.iter().map(|question| question.id).collect::<Vec<_>>(), [question_id]);
    let red = QuestionAnswer { option_ids: vec!["2".into()], text: None };
    core.call::<questions::Answer>(AnswerParams { thread_id, question_id, answer: red }).await;
    core.hear::<turns::Finished>(|_| true).await;
    assert_eq!(core.last_words(thread_id).await.trim(), "Answer to \"Which one?\": Red");
    assert!(core.call::<questions::List>(serde_json::from_str("{}").unwrap()).await.is_empty());
    core.stop().await;
}
