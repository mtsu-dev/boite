//! What a person and an agent say to each other.

use crate::core::{Core, Folder, words};
use api::{
    messages::{self, Part, Role, ToolStatus},
    permissions, questions,
    threads::{self, Phase, ProgressChanged, ThreadStatus},
    turns::{self, TurnStatus},
};

#[tokio::test]
async fn a_prompt_is_answered_and_kept() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;

    let turn = core.prompt(thread.id, "hello there\n/tool out\nbye").await;
    let turn = core.finished(turn.id).await;
    assert_eq!((turn.status, turn.usage.unwrap().output_tokens), (TurnStatus::Done, 3));

    let said = core.messages(thread.id).await;
    assert_eq!(said.iter().map(|message| message.head.role).collect::<Vec<_>>(), [Role::User, Role::Assistant]);
    assert_eq!(words(&said[1].parts), "hello there\nbye\n");
    let Part::Tool(call) = said[1].parts[1].read().unwrap() else { panic!("the call comes between the two texts") };
    assert_eq!((call.status, call.output.as_deref()), (ToolStatus::Done, Some("out")));

    // The agent names the conversation while it answers: its title may come before the end of the turn or after.
    let named = |row: &threads::Thread| row.status == ThreadStatus::Idle && row.title == "Echo: hello there bye";
    let row = core.hear::<threads::Updated>(|row| named(&row.0.read().unwrap())).await.0.read().unwrap();
    assert!(!row.unread);
    core.stop().await;
}

#[tokio::test]
async fn an_agent_waits_for_an_answer_and_for_a_permission() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;

    let turn = core.prompt(thread.id, "/ask which one?\n/allow rm it").await;
    let asked = core.hear::<questions::Asked>(|_| true).await.0;
    let answer = questions::QuestionAnswer { text: Some("this one".into()), ..Default::default() };
    core.call::<questions::Answer>(questions::AnswerParams { thread_id: thread.id, question_id: asked.id, answer })
        .await;
    let asked = core.hear::<permissions::Requested>(|_| true).await.0;
    core.call::<permissions::Answer>(permissions::AnswerParams {
        request_id: asked.id,
        decision: messages::Decision::Allow,
        always: false,
    })
    .await;

    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    assert_eq!(core.last_words(thread.id).await, "this one\nallowed\n");
    core.stop().await;
}

#[tokio::test]
async fn a_stopped_turn_makes_room_for_the_next() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;

    let first = core.prompt(thread.id, "/ask forever?").await;
    core.hear::<questions::Asked>(|_| true).await;
    let next = core.prompt(thread.id, "after").await;
    assert_eq!(next.status, TurnStatus::Queued);
    let stopped =
        core.call::<turns::Stop>(turns::StopParams { thread_id: thread.id, expected_turn_id: Some(first.id) }).await;
    assert!(stopped.stopped);
    assert_eq!(core.finished(first.id).await.status, TurnStatus::Stopped);
    assert_eq!(core.finished(next.id).await.status, TurnStatus::Done);
    assert_eq!(core.last_words(thread.id).await, "after\n");
    core.stop().await;
}

#[tokio::test]
async fn an_error_says_why_and_the_conversation_goes_on() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;

    let turn = core.prompt(thread.id, "/fail no luck").await;
    let turn = core.finished(turn.id).await;
    assert_eq!((turn.status, turn.error.as_deref()), (TurnStatus::Error, Some("no luck")));
    let turn = core.prompt(thread.id, "again").await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    core.stop().await;
}

#[tokio::test]
async fn a_prompt_stopped_before_its_agent_is_ready_is_never_answered() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;

    // This agent takes its time to leave, and the next prompt needs another one.
    let first = core.prompt(thread.id, "/linger 500\nfirst").await;
    core.finished(first.id).await;
    let other = serde_json::json!({ "threadId": thread.id, "model": "other" });
    core.call::<threads::Update>(serde_json::from_value(other).unwrap()).await;
    let second = core.prompt(thread.id, "second").await;
    core.call::<turns::Stop>(turns::StopParams { thread_id: thread.id, expected_turn_id: Some(second.id) }).await;
    assert_eq!(core.finished(second.id).await.status, TurnStatus::Stopped);

    let third = core.prompt(thread.id, "third").await;
    assert_eq!(core.finished(third.id).await.status, TurnStatus::Done);
    let said = core.messages(thread.id).await;
    let answers = said.iter().filter(|message| message.head.role == Role::Assistant);
    assert_eq!(answers.map(|message| words(&message.parts)).collect::<Vec<_>>(), ["first\n", "third\n"]);
    core.stop().await;
}

#[tokio::test]
async fn an_agent_that_cannot_be_started_is_an_error_and_not_a_loop() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let account = folder.journal();
    let id = thread.account_id.to_string();
    let its = "SELECT data FROM accounts WHERE id = ?1";
    let kept: String = account.query_row(its, [&id], |row| row.get(0)).unwrap();
    account.execute("DELETE FROM accounts", ()).unwrap();

    let turn = core.prompt(thread.id, "hello").await;
    let turn = core.finished(turn.id).await;
    assert_eq!(turn.status, TurnStatus::Error);
    assert!(turn.error.as_ref().unwrap().contains("account"), "{:?}", turn.error);

    account.execute("INSERT INTO accounts (id, data) VALUES (?1, ?2)", (id, kept)).unwrap();
    let turn = core.prompt(thread.id, "again").await;
    let turn = core.finished(turn.id).await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
    core.stop().await;
}

#[tokio::test]
async fn a_line_larger_than_any_buffer_comes_back_whole() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let long = "word".repeat(3 << 18);
    let turn = core.prompt(thread.id, &long).await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    assert!(core.last_words(thread.id).await == format!("{long}\n"), "all of it");
    core.stop().await;
}

#[tokio::test]
async fn a_person_sees_what_an_agent_is_at() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    core.prompt(thread.id, "/think hard\n/tool out\nbye now").await;
    let mut told = vec![];
    core.hear::<ProgressChanged>(|news| {
        told.push((news.progress.phase, news.progress.detail.is_some()));
        told.contains(&(Phase::Tool, true)) && news.progress.phase == Phase::Working
    })
    .await;
    assert_eq!(told[..3], [(Phase::Starting, false), (Phase::Thinking, false), (Phase::Tool, true)]);
    assert_eq!(told.len(), 4, "once each");
    core.stop().await;
}
