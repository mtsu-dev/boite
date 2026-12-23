//! The core ends in the middle of something, and another one takes its place.

use crate::core::{Core, Folder, soon};
use api::{
    composer, messages, questions, resources,
    turns::{self, TurnStatus},
};
use host::Host;
use serde_json::json;
use std::{
    io::{Read, Write},
    net::TcpStream,
    path::Path,
};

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
    core.subscribe(thread.id).await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    assert_eq!(core.last_words(thread.id).await, words, "every word, once");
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
    core.reply(&asked, "yes").await;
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

    let agent = format!("/proc/{agent}");
    soon("nobody asks for it any more", async || !Path::new(&agent).exists()).await;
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
    assert_eq!(core.turn(thread.id, "again").await.status, TurnStatus::Done);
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
        core.subscribe(thread.id).await;
        assert_eq!(core.turn(thread.id, "again").await.status, TurnStatus::Done);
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
    let later = json!({ "threadId": thread.id, "prompt": "/slow 200\nI waited", "clientRequestId": "later" });
    assert_eq!(core.ask::<composer::Enqueue>(later).await.status, composer::Standing::Queued);
    core.stop().await;

    let mut core = Core::start(&folder).await;
    core.subscribe(thread.id).await;
    let answered = core.hear::<turns::Finished>(|event| event.0.status == TurnStatus::Done).await;
    assert_eq!(answered.0.thread_id, thread.id);
    assert_eq!(core.last_words(thread.id).await, "I waited");
    core.stop().await;
}

#[tokio::test]
async fn a_repeated_request_is_one_turn_until_it_is_old() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let turn = core.prompt_as("once", thread.id, "hello").await;
    assert_eq!(core.prompt_as("once", thread.id, "hello").await.id, turn.id);
    core.finished(turn.id).await;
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

/// What the core answers to the script or the installer that asks for a path.
fn told(core: &Core, method: &str, path: &str, host: &str, token: &str) -> u16 {
    let mut stream = TcpStream::connect(core.url.trim_start_matches("http://")).unwrap();
    let head = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n");
    stream.write_all(format!("{head}Connection: close\r\nContent-Length: 0\r\n\r\n").as_bytes()).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer.split(' ').nth(1).unwrap().parse().unwrap()
}

#[tokio::test]
async fn whoever_ends_the_core_names_it_and_waits_for_its_agents() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let record = std::fs::read(folder.data().join("core.json")).unwrap();
    let pid = serde_json::from_slice::<serde_json::Value>(&record).unwrap()["pid"].clone();
    let idle = format!("/shutdown-if-idle?pid={pid}");
    let post = |path: &str| told(&core, "POST", path, "127.0.0.1", &core.token);
    assert_eq!(told(&core, "GET", "/shutdown-if-idle", "127.0.0.1", &core.token), 405);
    assert_eq!(told(&core, "POST", &idle, "127.0.0.1", "not the token"), 401);
    assert_eq!(told(&core, "POST", &idle, "other.example", &core.token), 403);
    assert_eq!([post("/shutdown-if-idle"), post("/shutdown-for-update?pid=1")], [412, 412]);

    let turn = core.prompt(thread, "/leave 60000 the build\n/ask go on?").await;
    let asked = core.hear::<questions::Asked>(|_| true).await.0;
    let post = |core: &Core, path: &str| told(core, "POST", path, "127.0.0.1", &core.token);
    assert_eq!(post(&core, &idle), 409);
    core.reply(&asked, "yes").await;
    core.finished(turn.id).await;
    assert_eq!(post(&core, &idle), 409, "what it left running is work too");
    core.call::<turns::Stop>(turns::StopParams { thread_id: thread, expected_turn_id: None }).await;
    soon("nothing is left running", async || core.row(thread).await.background_work.is_none()).await;
    assert_eq!(post(&core, &idle), 202);
    core.ended().await;
}
