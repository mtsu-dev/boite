//! A client that lost an answer says the same again, and one that says something else too early.

use super::turns;
use crate::core::{Core, Folder};
use api::{
    PROTOCOL, ThreadId,
    composer::Enqueue,
    questions::Asked,
    threads::ThreadStatus,
    turns::{Finished, Start, Steer, Stop, StopParams, TurnStatus},
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use yawc::{Frame, Options, WebSocket};

#[tokio::test]
async fn a_first_prompt_comes_with_its_conversation() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let like = core.thread(&folder).await;
    let host = core.url.trim_start_matches("http://");
    let stream = TcpStream::connect(host).await.unwrap();
    let mut line =
        WebSocket::handshake(format!("ws://{host}/rpc").parse().unwrap(), stream, Options::default()).await.unwrap();
    let hello =
        json!({ "protocolVersion": PROTOCOL, "token": core.token, "client": { "name": "far", "version": "1" } });
    let new = json!({
        "projectId": like.project_id, "providerId": like.provider_id, "accountId": like.account_id, "subscribe": true,
        "first": { "prompt": "hello", "clientRequestId": "first-one" },
    });
    for (id, method, params) in [(1, "hello", hello), (2, "threads.create", new)] {
        line.send(Frame::text(json!({ "id": id, "method": method, "params": params }).to_string())).await.unwrap();
    }
    // The client opens the conversation when it has the answer. What is said of it before that is lost to it.
    let mut heard = vec![];
    while heard.last().is_none_or(|said: &Value| said["method"] != "turn.finished") {
        heard.push(serde_json::from_slice(line.next().await.unwrap().payload()).unwrap());
    }
    let place = |wanted: &dyn Fn(&Value) -> bool| heard.iter().position(wanted).unwrap();
    let made = place(&|said| said["id"] == 2);
    let starts = ["turn.started", "message.started"].map(|name| place(&|said| said["method"] == name));
    assert!(starts.into_iter().all(|start| start > made), "{heard:#?}");

    let thread = heard[made]["result"]["id"].as_str().unwrap().parse::<ThreadId>().unwrap();
    let asked = json!({ "threadId": thread, "prompt": "hello", "clientRequestId": "first-one" });
    let turn = core.ask::<Start>(asked).await;
    let all = turns(&core, thread).await;
    assert_eq!(all.iter().map(|turn| turn.id).collect::<Vec<_>>(), [turn.id], "it is asked for as well, and is one");
    core.stop().await;
}

#[tokio::test]
async fn a_request_said_again_answers_the_same_turn_and_only_that() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let asked = json!({ "threadId": thread, "prompt": "once", "clientRequestId": "again-1" });
    let turn = core.ask::<Start>(asked.clone()).await;
    assert_eq!(core.ask::<Start>(asked.clone()).await.id, turn.id, "while it runs");
    core.finished(turn.id).await;
    assert_eq!(core.ask::<Start>(asked.clone()).await.id, turn.id, "and once it is over");
    assert_eq!(turns(&core, thread).await.len(), 1);

    let mut other = asked.clone();
    other["prompt"] = json!("something else");
    let why = core.refused::<Start>(other).await;
    assert!(why.message.contains("clientRequestId"), "{why:?}");
    let mut unnamed = asked;
    unnamed["clientRequestId"] = json!("not a name");
    assert!(core.refused::<Start>(unnamed).await.message.contains("URL-safe"));
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_at_work_takes_additions_and_no_second_turn() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let turn = core.prompt(thread, "/ask for how long?").await;
    core.hear::<Asked>(|_| true).await;

    let why = core.refused::<Start>(json!({ "threadId": thread, "prompt": "me too" })).await;
    let data = why.data.unwrap();
    assert!(why.message.contains("in-flight"), "{}", why.message);
    assert_eq!((&data["reason"], &data["threadId"]), (&json!("turn-in-flight"), &json!(thread)));
    // Whoever is refused sees what they did not know.
    assert_eq!(data["thread"]["status"], json!(ThreadStatus::Waiting));
    assert_eq!(turns(&core, thread).await.len(), 1);

    let added = json!({ "threadId": thread, "turnId": turn.id, "prompt": "one more", "clientRequestId": "more-1" });
    assert!(core.ask::<Steer>(added.clone()).await.accepted && core.ask::<Steer>(added.clone()).await.accepted);
    let mut other = added.clone();
    other["prompt"] = json!("another one");
    assert!(core.refused::<Steer>(other).await.message.contains("clientRequestId"));
    let mut late = added;
    (late["clientRequestId"], late["expectedSelectionVersion"]) = (json!("more-2"), json!(7));
    core.refused::<Steer>(late).await;

    core.call::<Stop>(StopParams { thread_id: thread, expected_turn_id: Some(turn.id) }).await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Stopped);
    core.stop().await;
}

#[tokio::test]
async fn a_queued_prompt_that_left_is_not_another_one() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let asked = json!({ "threadId": thread, "clientRequestId": "queued-1", "prompt": "go" });
    core.ask::<Enqueue>(asked.clone()).await;
    let started = core.hear::<Finished>(|_| true).await.0;
    assert_eq!(started.status, TurnStatus::Done);
    core.ask::<Enqueue>(asked.clone()).await;
    assert_eq!(turns(&core, thread).await.len(), 1, "it was said once");
    let mut other = asked;
    other["prompt"] = json!("go somewhere else");
    assert!(core.refused::<Enqueue>(other).await.message.contains("clientRequestId"));
    core.stop().await;
}
