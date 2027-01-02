//! What the interface reads in a refusal, to the letter: its own sentences and its next step hang on it.

use crate::core::{Core, Folder};
use api::{
    MessageId, Problem, ThreadId, TurnId,
    branches::Rewind,
    code,
    messages::List,
    moves::MoveCancel,
    plugins, providers,
    settings::Request,
    team::ResumeTeam,
    threads::{Archive, Compact, Get, ListChanges, Snooze},
    turns::{Resume, Start, Stop},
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

#[tokio::test]
async fn a_plugin_that_nobody_has_is_refused_by_field() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let (here, gone) = (folder.path(), folder.path().join("gone"));
    let id = "no-such-plugin";
    let run = |name: &str, cwd| json!({ "name": name, "args": [], "cwd": cwd });
    let refused = [
        ("path", core.refused::<plugins::Dev>(json!({ "path": gone })).await),
        ("path", core.refused::<plugins::Dev>(json!({ "path": here })).await),
        ("name", core.refused::<plugins::Run>(run("no-such-command", here)).await),
        ("name", core.refused::<plugins::Run>(run("No Such Command", here)).await),
        ("cwd", core.refused::<plugins::Run>(run("no-such-command", &gone)).await),
        ("id", core.refused::<plugins::SetEnabled>(json!({ "id": id, "enabled": false })).await),
        ("id", core.refused::<plugins::SetGrants>(json!({ "id": id, "grants": [] })).await),
        ("id", core.refused::<plugins::GetSettings>(json!({ "id": id })).await),
        ("id", core.refused::<plugins::SetSettings>(json!({ "id": id, "values": { "on": true } })).await),
        ("id", core.refused::<plugins::CheckUpdates>(json!({ "id": id })).await),
        ("previewId", core.refused::<plugins::Add>(json!({ "previewId": "gone" })).await),
    ];
    for (field, refused) in refused {
        let data = refused.data.unwrap_or_default();
        assert_eq!((refused.code, &data["field"]), (code::INVALID_PARAMS, &json!(field)), "{}", refused.message);
        assert!(data["expected"].is_string(), "{data}");
    }
    core.stop().await;
}

#[tokio::test]
async fn a_card_about_a_plugin_says_what_is_wrong_with_it() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    core.turn(id, "/say hello").await;
    let card = |page: &str, plugin| json!({ "threadId": id, "reason": "Standup", "page": page, "plugin": plugin });
    let url = "https://github.com/example/standup";
    core.ask::<Request>(card("plugins", json!({ "url": url }))).await;
    let again = core.refused::<Request>(card("plugins", json!({ "url": format!("{url}.git") }))).await;
    assert_eq!((again.code, again.data.unwrap()["field"].take()), (code::REFUSED, json!("plugin.url")));
    for (field, page, plugin) in [
        ("plugin.url", "plugins", json!({ "url": "http://example.com/standup" })),
        ("plugin.ref", "plugins", json!({ "url": "example/other", "ref": "-x" })),
        ("page", "general", json!({ "url": "example/other" })),
    ] {
        let refused = core.refused::<Request>(card(page, plugin)).await;
        let data = refused.data.unwrap_or_default();
        assert_eq!((refused.code, &data["field"]), (code::REFUSED, &json!(field)), "{}", refused.message);
        assert!(!data["expected"].is_null(), "{data}");
    }
    core.stop().await;
}

/// A person reads these after they pressed a button: each has a code, which the interface has words for.
#[tokio::test]
async fn what_a_button_meets_has_a_code() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    let says = |refused: Problem| {
        assert_eq!(refused.code, code::REFUSED, "{}", refused.message);
        refused.data.unwrap_or_default()["says"].take()
    };
    let thread = json!({ "threadId": id });
    assert_eq!(says(core.refused::<Compact>(thread.clone()).await), "compact-empty");
    assert_eq!(says(core.refused::<MoveCancel>(thread.clone()).await), "move-none");
    let late = json!({ "threadId": id, "turnId": TurnId::new() });
    assert_eq!(says(core.refused::<Resume>(late).await), "resume-late");

    let turn = core.prompt(id, "/ask ready?").await;
    core.hear::<api::questions::Asked>(|_| true).await;
    let busy = core.refused::<Archive>(json!({ "threadId": id, "onlyIfIdle": true })).await;
    let data = busy.data.unwrap();
    assert_eq!((&data["says"], &data["name"]), (&json!("work-turn"), &json!(core.row(id).await.title)));
    core.ask::<Stop>(thread.clone()).await;
    core.finished(turn.id).await;

    core.ask::<Archive>(thread.clone()).await;
    let until = json!({ "threadId": id, "until": api::Time::now().0 + 60_000 });
    assert_eq!(says(core.refused::<Snooze>(until).await), "archived-snooze");
    assert_eq!(says(core.refused::<ResumeTeam>(thread).await), "archived-team");
    core.stop().await;
}

/// What a client sent is not sent back to it whole.
#[tokio::test]
async fn a_refusal_repeats_no_more_than_the_start_of_a_long_value() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let long = "\u{e9}".repeat(1_000_000);
    let gone = core.misread::<Get>(json!({ "threadId": long })).await;
    assert_eq!(gone.code, code::NOT_FOUND);
    assert!(gone.message.starts_with("unknown thread \u{e9}\u{e9}") && gone.message.ends_with("..."));
    let said = json!(gone).to_string();
    assert!(said.len() < 100_000, "{} bytes", said.len());
    assert_eq!(gone.data.unwrap()["field"], "threadId");
    core.stop().await;
}

/// A form puts a refusal beside the field it is about.
#[tokio::test]
async fn what_is_refused_names_the_field_it_is_about() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    for (method, params, field) in [
        ("todos.add", json!({ "threadId": id, "text": " " }), "text"),
        ("todos.add", json!({ "threadId": id, "text": "x".repeat(5_000) }), "text"),
        ("quotas.list", json!({ "requestId": "" }), "requestId"),
        ("brain.configure", json!({ "path": null, "enabled": true }), "path"),
        ("telemetry.export", json!({}), "mode"),
        ("agents.brain.get", json!({}), "agentId"),
    ] {
        let refused = core.client.raw(method, &params).await.expect_err(method);
        let data = refused.data.unwrap_or_default();
        assert_eq!(data["field"], field, "{method} {params}: {} {data}", refused.message);
        assert!(data["expected"].is_string(), "{method}: {data}");
    }
    core.stop().await;
}

/// What several methods have in common is read last, and is named all the same.
#[tokio::test]
async fn a_field_that_methods_share_is_named_when_it_is_wrong() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    for (method, params, field) in [
        ("agents.brain.get", json!({ "agentId": 123 }), "agentId"),
        ("agents.session.new", json!({ "agentId": 123 }), "agentId"),
        ("threads.fork", json!({ "messageId": MessageId::new(), "threadId": 123 }), "threadId"),
    ] {
        let refused = core.client.raw(method, &params).await.expect_err(method);
        let data = refused.data.unwrap_or_default();
        assert_eq!(data["field"], field, "{method} {params}: {} {data}", refused.message);
    }
    let refused = core.client.raw("agents.session.new", &json!({ "agentId": "zzz" })).await.unwrap_err();
    let data = json!({ "agentId": "zzz", "field": "agentId" });
    assert_eq!((refused.code, &*refused.message, refused.data), (code::NOT_FOUND, "unknown agent zzz", Some(data)));
    core.stop().await;
}
