//! What a person and an agent say to each other.

use crate::core::{Core, Folder, words};
use api::{
    messages::{self, Part, Role, ToolStatus},
    permissions, questions,
    threads::{self, ThreadStatus},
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

    let row =
        core.hear::<threads::Updated>(|row| row.0.read().unwrap().status == ThreadStatus::Idle).await.0.read().unwrap();
    assert_eq!((row.title.as_str(), row.unread), ("hello there", false));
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
