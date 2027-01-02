//! What a person and an agent say to each other.

use crate::core::{Core, Folder, words};
use api::{
    PROTOCOL,
    messages::{Decision, Part, Role, ToolStatus},
    questions,
    threads::{self, Phase, ProgressChanged, ThreadStatus},
    turns::{self, TurnStatus},
};
use futures_util::SinkExt;
use serde_json::json;
use std::time::Duration;
use tokio::net::TcpStream;
use yawc::{Frame, Options, WebSocket};

#[tokio::test]
async fn a_prompt_is_answered_and_kept() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;

    let turn = core.turn(thread.id, "hello there\n/tool out\nbye").await;
    assert_eq!((turn.status, turn.usage.unwrap().output_tokens), (TurnStatus::Done, 3));

    let said = core.messages(thread.id).await;
    assert_eq!(said.iter().map(|message| message.head.role).collect::<Vec<_>>(), [Role::User, Role::Assistant]);
    assert_eq!(words(&said[1].parts), "hello there\nbye");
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
    core.reply(&asked, "this one").await;
    core.decide(Decision::Allow).await;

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
    let stopped =
        core.call::<turns::Stop>(turns::StopParams { thread_id: thread.id, expected_turn_id: Some(first.id) }).await;
    assert!(stopped.stopped);
    assert_eq!(core.finished(first.id).await.status, TurnStatus::Stopped);
    assert_eq!(core.turn(thread.id, "after").await.status, TurnStatus::Done);
    assert_eq!(core.last_words(thread.id).await, "after");
    core.stop().await;
}

#[tokio::test]
async fn an_error_says_why_and_the_conversation_goes_on() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;

    let turn = core.turn(thread.id, "/fail no luck").await;
    assert_eq!((turn.status, turn.error.as_deref()), (TurnStatus::Error, Some("no luck")));
    assert_eq!(core.turn(thread.id, "again").await.status, TurnStatus::Done);
    core.stop().await;
}

#[tokio::test]
async fn a_prompt_stopped_before_its_agent_is_ready_is_never_answered() {
    let folder = Folder::new();
    folder.offers("pair", &["one", "other"]);
    let mut core = Core::start(&folder).await;
    let thread = core.thread_with(&folder, "pair").await;

    // This agent takes its time to leave, and the next prompt needs another one.
    core.turn(thread.id, "/linger 500\nfirst").await;
    let other = serde_json::json!({ "threadId": thread.id, "model": "other" });
    core.ask::<threads::Update>(other).await;
    let second = core.prompt(thread.id, "second").await;
    core.call::<turns::Stop>(turns::StopParams { thread_id: thread.id, expected_turn_id: Some(second.id) }).await;
    assert_eq!(core.finished(second.id).await.status, TurnStatus::Stopped);

    assert_eq!(core.turn(thread.id, "third").await.status, TurnStatus::Done);
    let said = core.messages(thread.id).await;
    let answers = said.iter().filter(|message| message.head.role == Role::Assistant);
    let answers: Vec<_> = answers.map(|message| words(&message.parts)).collect();
    assert!(answers.len() == 2 && answers[1].ends_with("Current user request:\nthird"), "{answers:?}");
    core.stop().await;
}

#[tokio::test]
async fn a_prompt_waits_for_an_account_that_is_there() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let account = folder.journal();
    let id = thread.account_id.to_string();
    let its = "SELECT data FROM accounts WHERE id = ?1";
    let kept: String = account.query_row(its, [&id], |row| row.get(0)).unwrap();
    account.execute("DELETE FROM accounts", ()).unwrap();

    let hello = serde_json::json!({ "threadId": thread.id, "prompt": "hello" });
    let refused = core.refused::<turns::Start>(hello).await;
    assert_eq!((refused.code, &refused.data.unwrap()["accountId"]), (api::code::REFUSED, &serde_json::json!(id)));
    let refused = core.refused::<threads::Update>(serde_json::json!({ "threadId": thread.id, "model": null })).await;
    assert!(refused.message.contains("The account of this conversation was removed."), "{}", refused.message);
    assert_eq!(core.change(thread.id, serde_json::json!({ "title": "Kept" })).await.title, "Kept");
    // A title that shows nothing is no title.
    assert_eq!(core.change(thread.id, serde_json::json!({ "title": "\u{200b}\u{200b}" })).await.title, "Kept");

    account.execute("INSERT INTO accounts (id, data) VALUES (?1, ?2)", (id, kept)).unwrap();
    let turn = core.turn(thread.id, "again").await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
    core.stop().await;
}

/// A page cuts a text in the middle of a character, and its socket takes that.
#[tokio::test]
async fn words_cut_in_the_middle_of_a_character_are_taken() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let host = core.url.trim_start_matches("http://");
    let stream = TcpStream::connect(host).await.unwrap();
    let path = format!("ws://{host}/rpc").parse().unwrap();
    let mut page = WebSocket::handshake(path, stream, Options::default()).await.unwrap();
    let hello =
        json!({ "protocolVersion": PROTOCOL, "token": core.token, "client": { "name": "page", "version": "1" } });
    let title = json!({ "threadId": thread, "title": "A name cut HALF" });
    let prompt = json!({ "threadId": thread, "prompt": "words cut HALF" });
    for (id, method, params) in [(1, "hello", hello), (2, "threads.update", title), (3, "turns.start", prompt)] {
        let said = json!({ "id": id, "method": method, "params": params }).to_string();
        page.send(Frame::text(said.replace("HALF", r"\ud83d"))).await.unwrap();
    }
    core.hear::<turns::Finished>(|turn| turn.0.thread_id == thread).await;
    assert_eq!(core.last_words(thread).await, "words cut \u{FFFD}");
    assert_eq!(core.row(thread).await.title, "A name cut \u{FFFD}");
    core.stop().await;
}

#[tokio::test]
async fn a_line_larger_than_any_buffer_comes_back_whole() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let long = "word".repeat(3 << 18);
    assert_eq!(core.turn(thread.id, &format!("/say {long}")).await.status, TurnStatus::Done);
    assert!(core.last_words(thread.id).await == long, "all of it");
    core.stop().await;
}

#[tokio::test]
async fn a_person_sees_what_an_agent_is_at() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let turn = core.prompt(thread.id, "/think hard\n/tool out\nbye now").await.id;
    let mut told = vec![];
    core.hear::<ProgressChanged>(|news| {
        told.push((news.progress.phase, news.progress.detail.is_some()));
        told.contains(&(Phase::Tool, true)) && news.progress.phase == Phase::Working
    })
    .await;
    assert_eq!(told[..3], [(Phase::Starting, false), (Phase::Thinking, false), (Phase::Tool, true)]);
    assert_eq!(told.len(), 4, "once each");
    core.finished(turn).await;

    // A call that goes on is more of the same, as what it writes is.
    let turn = core.prompt(thread.id, "/build 2500").await.id;
    let mut calls = async || {
        let of_a_call = |news: &ProgressChanged| news.progress.turn_id == turn && news.progress.phase == Phase::Tool;
        core.hear::<ProgressChanged>(of_a_call).await.progress
    };
    let (first, then) = (calls().await, calls().await);
    assert_eq!(first.since, then.since);
    assert!(then.at - first.at >= Duration::from_secs(1), "{first:?} {then:?}");
    core.stop().await;
}

/// The interface counts how long nothing came: one that writes for minutes did not stop at its first word.
#[tokio::test]
async fn an_agent_that_goes_on_with_the_same_is_said_to_every_second() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    core.prompt(thread.id, "/slow 200\none two three four five six seven eight nine ten").await;
    let mut told = vec![];
    core.hear::<ProgressChanged>(|news| {
        told.extend((news.progress.phase == Phase::Working).then(|| news.progress.clone()));
        told.len() == 2
    })
    .await;
    assert_eq!(told[0].since, told[1].since);
    assert!(told[1].at - told[0].at >= Duration::from_secs(1), "{told:?}");
    core.stop().await;
}

#[tokio::test]
async fn a_person_sees_that_an_agent_goes_on_or_is_only_heard() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    core.prompt(thread.id, "one\n/pause 1100\ntwo\n/pause 1100\n/alive\n/pause 100").await;
    let mut told = vec![];
    core.hear::<ProgressChanged>(|news| {
        let now = &news.progress;
        told.push(now.clone());
        now.provider_at.is_some_and(|heard| heard.0 - now.at.0 > 1000)
    })
    .await;
    let [begins, works, goes_on, is_heard] = &told[..] else { panic!("{told:?}") };
    assert_eq!((begins.phase, begins.provider_at), (Phase::Starting, None));
    assert!([works, goes_on, is_heard].iter().all(|now| (now.phase, now.since) == (Phase::Working, works.since)));
    assert_eq!((works.provider_at, goes_on.provider_at), (Some(works.at), Some(goes_on.at)));
    assert!(goes_on.at.0 - works.at.0 >= 1000, "{told:?}");
    core.stop().await;
}
