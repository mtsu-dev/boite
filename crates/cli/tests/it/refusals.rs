//! What the interface reads in a refusal, to the letter: its own sentences and its next step hang on it.

use crate::core::{Core, Folder};
use api::{
    MessageId, ThreadId,
    branches::Rewind,
    code,
    messages::List,
    providers,
    threads::{Archive, Get, ListChanges, Snooze},
    turns::Start,
};
use serde_json::json;

#[tokio::test]
async fn a_conversation_that_is_put_away_says_so_in_its_data() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    core.ask::<Archive>(json!({ "threadId": id })).await;
    let refused = core.refused::<Start>(json!({ "threadId": id, "prompt": "hello" })).await;
    let data = refused.data.unwrap();
    assert_eq!((refused.code, &data["field"], &data["expected"]), (code::REFUSED, &json!("archived"), &json!(false)));
    let until = api::Time::now().0 + 60_000;
    let refused = core.refused::<Snooze>(json!({ "threadId": id, "until": until })).await;
    assert_eq!((refused.code, refused.data.unwrap()["field"].take()), (code::REFUSED, json!("threadId")));
    core.stop().await;
}

#[tokio::test]
async fn a_list_that_cannot_be_followed_is_asked_for_whole() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let cursor = core.ask::<ListChanges>(json!({})).await.cursor;
    let run = &cursor.run;
    let cases = [
        (json!({ "since": null }), "since"),
        (json!({ "since": { "run": "", "seq": 0 } }), "since.run"),
        (json!({ "since": { "run": run, "seq": -1 } }), "since.seq"),
        (json!({ "page": "elsewhere" }), "page"),
    ];
    for (asked, field) in cases {
        let refused = core.misread::<ListChanges>(asked).await;
        let data = refused.data.unwrap();
        assert_eq!((refused.code, &data["field"]), (code::INVALID_PARAMS, &json!(field)));
        assert!(data["expected"].is_string(), "{data}");
    }
    core.stop().await;
}

#[tokio::test]
async fn what_is_gone_is_not_found() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let (id, gone, message) = (core.thread(&folder).await.id, ThreadId::new(), MessageId::new());
    let missing = core.refused::<Get>(json!({ "threadId": gone })).await;
    assert_eq!((missing.code, missing.data), (code::NOT_FOUND, Some(json!({ "threadId": gone }))));
    let missing = core.refused::<List>(json!({ "threadId": id, "before": message })).await;
    assert_eq!((missing.code, missing.data), (code::NOT_FOUND, Some(json!({ "messageId": message }))));
    // One of another conversation cannot be edited here, which the client may do something about.
    let refused = core.refused::<Rewind>(json!({ "threadId": id, "messageId": message })).await;
    assert_eq!((refused.code, refused.data.unwrap()["field"].take()), (code::REFUSED, json!("messageId")));
    core.stop().await;
}

#[tokio::test]
async fn an_agent_that_is_turned_off_is_away() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    core.turn(id, "hello").await;
    core.ask::<providers::SetEnabled>(json!({ "providerId": "echo", "enabled": false })).await;
    let refused = core.refused::<Start>(json!({ "threadId": id, "prompt": "more" })).await;
    let data = refused.data.unwrap();
    assert_eq!(
        (refused.code, &data["disabled"], &data["providerId"]),
        (code::UNAVAILABLE, &json!(true), &json!("echo"))
    );
    assert!(refused.message.contains(" is turned off on this machine"), "{}", refused.message);
    core.stop().await;
}
