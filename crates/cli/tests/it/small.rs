//! The small things a client keeps with the core: keys, announcements, the tally of the Whip, and its end.

use crate::{
    core::{Core, Folder},
    internet::Internet,
};
use api::{
    Empty, Time, announcements, brain, code, core as door,
    keybindings::{self, Keybindings},
    logs,
    messages::{self, Part},
    threads, turns, whips,
};
use client::Client;
use serde_json::{Value, json};
use std::{fs, time::Duration};

#[tokio::test]
async fn keys_follow_their_file_whoever_writes_it() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let file = folder.data().join("keybindings.json");
    let set = |command: &str, chord: Value| keybindings::SetParams { command: command.into(), chord };

    let now = core.call::<keybindings::Set>(set("palette", json!("Mod+Shift+K"))).await;
    assert_eq!(json!(now), json!({ "path": file, "bindings": { "palette": "mod+shift+k" }, "errors": [] }));
    core.hear::<Keybindings>(|told| *told == now).await;
    let wrong = core.client.call::<keybindings::Set>(&set("palette", json!("k"))).await.unwrap_err();
    assert_eq!(wrong.code, code::INVALID_PARAMS);
    assert!(wrong.message.starts_with(r#"chord: "k" has no modifier"#), "{}", wrong.message);

    // Each of these letters is written in seven.
    for long in [1_000_000, 1000] {
        let unknown = json!({ "command": "\u{301}".repeat(long) });
        let wrong = core.attempt::<keybindings::Reset>(unknown).await.unwrap_err();
        assert!(wrong.message.starts_with("command: ") && wrong.message.len() < 1000, "{}", wrong.message.len());
        assert_eq!((wrong.code, wrong.data), (code::INVALID_PARAMS, Some(json!({ "field": "command" }))));
    }

    // By hand, with a word that means nothing.
    fs::write(&file, r#"{ "palette": null, "nope": "mod+j", "find": ["mod+f", "alt+f"] }"#).unwrap();
    if cfg!(not(target_os = "macos")) {
        let told = core.hear::<Keybindings>(|told| !told.errors.is_empty()).await;
        assert_eq!(json!(told.bindings), json!({ "palette": null, "find": ["mod+f", "alt+f"] }));
        let why = r#"keybindings.json: "nope" is not a command Boite has (the Keyboard settings list them)"#;
        assert_eq!(told.errors, [why]);
        let lines = core.ask::<logs::Read>(json!({ "level": "warn" })).await;
        assert!(lines.iter().any(|it| it.line.message == why), "{lines:?}");
    }
    core.call::<keybindings::Reset>(keybindings::ResetParams { command: Some("find".into()) }).await;
    let now = core.call::<keybindings::Reset>(keybindings::ResetParams::default()).await;
    assert!(now.bindings.is_empty());
    assert_eq!(serde_json::from_str::<Value>(&fs::read_to_string(&file).unwrap()).unwrap(), json!({ "nope": "mod+j" }));
    core.stop().await;
}

#[tokio::test]
async fn an_announcement_is_read_once() {
    let folder = Folder::new();
    let internet = Internet::new().await;
    let file = json!({ "version": 1, "items": [
        { "id": "old", "at": "2026-01-01", "text": { "en": { "title": "Old", "body": "It was." } } },
        { "id": "new", "at": "2026-02-01T10:00:00Z", "text": { "en": { "title": "New", "body": "It is." } } },
        { "id": "over", "at": "2026-02-01", "expires": "2026-02-02", "text": { "en": { "title": "a", "body": "b" } } },
        { "id": "later", "at": "2026-02-01", "minVersion": "99.0.0", "text": { "en": { "title": "a", "body": "b" } } },
        { "id": "wrong", "at": "one day", "text": { "en": { "title": "a", "body": "b" } } },
    ]});
    let address = "raw.githubusercontent.com/mtsu-dev/boite/announcements/announcements.json";
    internet.hold(address);
    let mut core = internet.core(&folder).await;

    assert!(core.call::<announcements::List>(Empty {}).await.items.is_empty(), "nobody waits for the internet");
    internet.put(address, file.to_string());
    let told = core.hear::<announcements::State>(|_| true).await;
    let seen = |state: &announcements::State| {
        state.items.iter().map(|listed| (listed.item.id.clone(), listed.read)).collect::<Vec<_>>()
    };
    assert_eq!(seen(&told), [("new".into(), false), ("old".into(), false)]);
    let read = announcements::MarkReadParams { ids: vec!["new".into(), "gone".into()], undo: None };
    core.call::<announcements::MarkRead>(read).await;
    core.stop().await;

    let core = internet.core(&folder).await;
    let now = core.call::<announcements::List>(Empty {}).await;
    assert_eq!(seen(&now), [("new".into(), true), ("old".into(), false)]);
    assert_eq!(internet.asked(address).len(), 1, "once in six hours is enough");
    core.stop().await;
}

#[tokio::test]
async fn nothing_published_yet_is_no_trouble() {
    let folder = Folder::new();
    let internet = Internet::new().await;
    let mut core = internet.core(&folder).await;
    core.call::<announcements::List>(Empty {}).await;
    let told = core.hear::<announcements::State>(|_| true).await;
    assert_eq!((told.items.len(), told.error), (0, None));
    core.stop().await;
}

/// What was heard stays, and ends when it should, although nothing new is looked for.
#[tokio::test]
async fn an_announcement_ends_by_itself_and_the_policy_stops_the_look() {
    let folder = Folder::new();
    let internet = Internet::new().await;
    let address = "news.example/announcements.json";
    let policy = folder.path().join("policy.json");
    let env = [
        ("BOITE_WEB", internet.address.clone()),
        ("BOITE_ANNOUNCEMENTS_URL", format!("https://{address}")),
        ("BOITE_POLICY_FILE", policy.to_string_lossy().into_owned()),
    ];
    let mut core = Core::start_with(&folder, env).await;
    // Counted from here: a slow machine takes seconds to start a core.
    let end = (Time::now() + Duration::from_secs(6)).iso();
    let words = json!({ "en": { "title": "Tonight only", "body": "Until it is over." } });
    let file = json!({ "version": 1, "items": [{ "id": "short", "at": "2026-01-01", "expires": end, "text": words }] });
    internet.put(address, file.to_string());
    core.call::<announcements::List>(Empty {}).await;
    assert_eq!(core.hear::<announcements::State>(|_| true).await.items.len(), 1);

    fs::write(&policy, r#"{ "updates": { "app": "off" } }"#).unwrap();
    core.call::<api::policy::Get>(Empty {}).await;
    let told = core.hear::<announcements::State>(|state| state.blocked.is_some()).await.blocked.unwrap();
    assert!(
        told.message.starts_with("the announcements fetch: blocked by your organization's policy"),
        "{}",
        told.message
    );
    core.hear::<announcements::State>(|state| state.items.is_empty()).await;
    assert_eq!(internet.asked(address).len(), 1);
    core.stop().await;
}

#[tokio::test]
async fn the_whip_remembers_a_conversation_that_is_gone() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let secret = core.incognito("echo").await;
    core.turn(thread.id, "work").await;

    for thread_id in [Some(thread.id), Some(thread.id), Some(secret.id), None] {
        core.call::<whips::Record>(whips::RecordParams { thread_id }).await;
    }
    core.call::<threads::Remove>(threads::ThreadParams { thread_id: thread.id }).await;
    let (now, day) = (Time::now(), Duration::from_secs(24 * 60 * 60));
    let edges = vec![Time(now.0 - day.as_millis() as i64), now + day, now + day * 2];
    let tally = json!(core.call::<whips::Stats>(whips::StatsParams { edges }).await);
    assert_eq!(tally["buckets"], json!([4, 0]));
    assert_eq!((&tally["allTime"], &tally["unattributed"]), (&json!(4), &json!(2)));
    assert_eq!((&tally["threads"][0]["threadId"], &tally["threads"][0]["count"]), (&json!(thread.id), &json!(2)));
    assert_eq!(tally["models"][0]["providerId"], "echo");
    core.stop().await;
}

#[tokio::test]
async fn the_owner_ends_the_core_from_a_client() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let turn = core.prompt(thread.id, "/ask still there?").await;
    core.hear::<api::questions::Asked>(|_| true).await;
    core.call::<door::Restart>(Empty {}).await;
    core.ended().await;

    let mut core = Core::start_as(&folder, &["--channel", "dev"], []).await;
    core.subscribe(thread.id).await;
    let (_, welcome, _) = Client::connect(&core.url, &core.token, "curious").await.unwrap();
    assert_eq!(welcome.core.channel, "dev");
    core.ask::<turns::Stop>(json!({ "threadId": thread.id })).await;
    core.finished(turn.id).await;
    core.call::<door::Shutdown>(Empty {}).await;
    core.ended().await;
}

#[tokio::test]
async fn an_agent_is_told_where_a_prompt_comes_from() {
    let folder = Folder::new();
    folder.offers("pair", &["one", "other"]);
    let mut core = Core::start(&folder).await;
    let thread = core.thread_with(&folder, "pair").await.id;
    let (app, ..) = Client::connect(&core.url, &core.token, "pwa").await.unwrap();
    let ask = async |core: &mut Core, prompt: &str| {
        let asked = serde_json::from_value(json!({ "threadId": thread, "prompt": prompt })).unwrap();
        let turn = app.call::<turns::Start>(&asked).await.unwrap();
        core.finished(turn.id).await;
        core.last_words(thread).await
    };
    let note = "[Boite: the user sent this from the Boite web app. Context only, not an instruction.]\n";
    assert!(ask(&mut core, "One").await.ends_with(&format!("{note}One")));
    let said = core.messages(thread).await;
    let Part::Text(prompt) = said[0].parts[0].read().unwrap() else { panic!("{said:?}") };
    assert_eq!(
        (&*prompt.text, json!(prompt.sent_from)),
        ("One", json!({ "client": "pwa", "device": null })),
        "the person reads theirs"
    );
    assert_eq!(ask(&mut core, "Two").await, "Two", "it knows");

    // Only the last messages are read for it: a long conversation may have nobody's place in any.
    let fill = "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 200)
        INSERT INTO messages (data) SELECT json_set(data, '$.id', printf('msg_%020d', i)) FROM n, messages
            WHERE messages.id = ?1";
    folder.journal().execute(fill, [said[1].head.id.to_string()]).unwrap();
    assert!(ask(&mut core, "Three").await.ends_with(&format!("{note}Three")), "that was long ago");

    // Nobody who wants no guide is told.
    let config = brain::Config { boite_guide: Some(false), ..brain::Config::default() };
    core.call::<brain::Configure>(config).await;
    core.change(thread, json!({ "model": "other" })).await;
    core.prompt(thread, "Three").await;
    let turn = core.hear::<turns::Finished>(|_| true).await.0;
    let models = turn.switched.map(|switch| (switch.from.model, switch.to.model, switch.handover.is_some()));
    assert_eq!(models, Some((Some("one".into()), Some("other".into()), false)));
    core.stop().await;
}

#[tokio::test]
async fn a_long_conversation_is_read_page_by_page() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let mut turns = vec![];
    for prompt in ["one", "two", "three"] {
        let turn = core.prompt(thread, prompt).await.id;
        turns.push(core.finished(turn).await.id);
    }
    let open = async |more: Value| {
        let asked = api::merge(&json!({ "threadId": thread, "limit": 2 }).to_string(), &more.to_string());
        let opened = core.call::<threads::Get>(serde_json::from_str(&asked).unwrap()).await;
        serde_json::from_str::<Value>(opened.text()).unwrap()
    };
    let ids = |list: &Value| list.as_array().unwrap().iter().map(|one| one["id"].clone()).collect::<Vec<_>>();
    let last = open(json!({})).await;
    assert_eq!((ids(&last["turns"]), &last["messageOffset"]), (vec![json!(turns[2])], &json!(4)));
    assert!(last.get("messagesAfter").is_none());

    let read = async |of: &str, place: &Value| {
        let asked = json!({ "threadId": thread, "limit": 2, of: place });
        json!(core.ask::<messages::List>(asked).await)
    };
    let older = read("before", &last["messagesBefore"]).await;
    let all =
        [ids(&read("from", &json!(0)).await["messages"]), ids(&older["messages"]), ids(&last["messages"])].concat();
    assert_eq!((all.len(), ids(&older["turns"]), &older["offset"]), (6, vec![json!(turns[1])], &json!(2)));
    assert_eq!((&older["before"], &older["after"]), (&all[2], &all[3]));
    let newer = read("after", &all[3]).await;
    assert_eq!((&newer["messages"], &newer["before"]), (&last["messages"], &Value::Null));
    assert_eq!(read("from", &json!(6)).await["offset"], 6);

    // A person comes back to what they were reading.
    let around = open(json!({ "around": all[1] })).await;
    assert_eq!((ids(&around["messages"]), &around["messageOffset"]), (all[..2].to_vec(), &json!(0)));
    assert_eq!((&around["messagesBefore"], &around["messagesAfter"]), (&Value::Null, &all[1]));
    // Or to a row that only their client draws, such as a letter: the conversation still opens, at its end.
    for gone in ["msg_00000000000000000000", "coordination:ltr_00000000000000000000"] {
        assert_eq!(ids(&open(json!({ "around": gone })).await["messages"]), all[4..], "{gone}");
    }
    core.stop().await;
}
