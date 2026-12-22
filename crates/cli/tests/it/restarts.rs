//! The core ends in the middle of something, and another one takes its place.

use crate::core::{Core, Folder, PATIENCE};
use api::{messages, questions, resources, turns::TurnStatus};
use host::Host;
use std::{path::Path, time::Duration};
use tokio::time::{sleep, timeout};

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

#[cfg(target_os = "linux")]
#[tokio::test]
async fn an_agent_whose_core_never_comes_back_ends() {
    let folder = Folder::new();
    let mut core = Core::start_with(&folder, [("BOITE_HOST_ALONE", "1".into())]).await;
    let thread = core.thread(&folder).await;
    core.prompt(thread.id, "/ask forever?").await;
    core.hear::<questions::Asked>(|_| true).await;
    let agent = core.call::<resources::List>(api::Empty {}).await[0].live[0].pid;
    core.crash().await;

    let gone = async {
        while Path::new(&format!("/proc/{agent}")).exists() {
            sleep(Duration::from_millis(20)).await;
        }
    };
    timeout(PATIENCE, gone).await.expect("nobody asks for it any more");
}

#[tokio::test]
async fn a_conversation_outlives_its_host() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let turn = core.prompt(thread.id, "/ask forever?").await;
    core.hear::<questions::Asked>(|_| true).await;

    // The host has one core at a time: this takes the place of the real one, and ends it with its agents.
    let program = Path::new(env!("CARGO_BIN_EXE_boite"));
    let (host, _) = Host::connect(&folder.data(), program).await.unwrap();
    host.stop().await;

    let turn = core.finished(turn.id).await;
    assert_eq!(turn.status, TurnStatus::Error);
    assert!(turn.error.as_ref().unwrap().contains("the host ended"), "{:?}", turn.error);
    let turn = core.prompt(thread.id, "again").await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    core.stop().await;
}

#[tokio::test]
async fn an_agent_the_journal_no_longer_understands_ends_alone() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let (thread, other) = (core.thread(&folder).await, core.thread(&folder).await);
    core.prompt(thread.id, "/ask forever?").await;
    core.hear::<questions::Asked>(|_| true).await;
    core.crash().await;
    folder.journal().execute("UPDATE runs SET data = '{}'", ()).unwrap();

    let mut core = Core::start(&folder).await;
    let opened = core.open(thread.id).await;
    assert_eq!((&opened["status"], &opened["turns"][0]["status"]), (&"error".into(), &"error".into()));
    for thread in [thread, other] {
        core.call::<api::threads::Subscribe>(api::threads::ThreadParams { thread_id: thread.id }).await;
        let turn = core.prompt(thread.id, "again").await;
        assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    }
    core.stop().await;
}

#[tokio::test]
async fn what_waited_when_boite_closed_is_answered_when_it_opens() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    core.prompt(thread.id, "/ask forever?").await;
    core.hear::<questions::Asked>(|_| true).await;
    let waiting = core.prompt(thread.id, "/slow 200\nI waited").await;
    core.stop().await;

    let mut core = Core::start(&folder).await;
    core.call::<api::threads::Subscribe>(api::threads::ThreadParams { thread_id: thread.id }).await;
    assert_eq!(core.finished(waiting.id).await.status, TurnStatus::Done);
    assert_eq!(core.last_words(thread.id).await, "I waited\n");
    core.stop().await;
}

#[tokio::test]
async fn a_repeated_request_is_one_turn_until_it_is_old() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let turn = core.prompt_as("once", thread.id, "hello").await;
    assert_eq!(core.prompt_as("once", thread.id, "hello").await.id, turn.id);
    core.crash().await;
    folder.journal().execute_batch("UPDATE requests SET at = 0; UPDATE timers SET at = 0").unwrap();

    let core = Core::start(&folder).await;
    assert_ne!(core.prompt_as("once", thread.id, "hello").await.id, turn.id);
    core.stop().await;
}

#[cfg(unix)]
#[tokio::test]
async fn nobody_else_can_look_into_the_data_folder() {
    use std::os::unix::fs::PermissionsExt;
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    assert_eq!(folder.data().metadata().unwrap().permissions().mode() & 0o777, 0o700);
    core.stop().await;
}
