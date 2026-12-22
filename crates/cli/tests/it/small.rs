//! The small things a client keeps with the core: keys, announcements, the tally of the Whip, and its end.

use crate::{
    core::{Core, Folder},
    internet::Internet,
};
use api::{
    Empty, Time, announcements, brain, code, core as door,
    keybindings::{self, Keybindings},
    messages::{self, Part},
    threads, turns, whips,
};
use client::Client;
use serde_json::{Value, json};
use std::fs;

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

    // By hand, with a word that means nothing.
    fs::write(&file, r#"{ "palette": null, "nope": "mod+j", "find": ["mod+f", "alt+f"] }"#).unwrap();
    if cfg!(not(target_os = "macos")) {
        let told = core.hear::<Keybindings>(|told| !told.errors.is_empty()).await;
        assert_eq!(json!(told.bindings), json!({ "palette": null, "find": ["mod+f", "alt+f"] }));
        assert!(told.errors[0].contains(r#""nope" is not a command Boite has"#), "{:?}", told.errors);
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
    internet.put(address, file.to_string());
    let mut core = Core::start_with(&folder, [("BOITE_WEB", internet.address.clone())]).await;

    assert!(core.call::<announcements::List>(Empty {}).await.items.is_empty(), "nobody waits for the internet");
    let told = core.hear::<announcements::State>(|_| true).await;
    let seen = |state: &announcements::State| {
        state.items.iter().map(|listed| (listed.item.id.clone(), listed.read)).collect::<Vec<_>>()
    };
    assert_eq!(seen(&told), [("new".into(), false), ("old".into(), false)]);
    let read = announcements::MarkReadParams { ids: vec!["new".into(), "gone".into()], undo: None };
    core.call::<announcements::MarkRead>(read).await;
    core.stop().await;

    let core = Core::start_with(&folder, [("BOITE_WEB", internet.address.clone())]).await;
    let now = core.call::<announcements::List>(Empty {}).await;
    assert_eq!(seen(&now), [("new".into(), true), ("old".into(), false)]);
    assert_eq!(internet.asked(address).len(), 1, "once in six hours is enough");
    core.stop().await;
}

#[tokio::test]
async fn the_whip_remembers_a_conversation_that_is_gone() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let secret = core.incognito("echo").await;
    let turn = core.prompt(thread.id, "work").await;
    core.finished(turn.id).await;

    for thread_id in [Some(thread.id), Some(thread.id), Some(secret.id), None] {
        core.call::<whips::Record>(whips::RecordParams { thread_id }).await;
    }
    core.call::<threads::Remove>(threads::ThreadParams { thread_id: thread.id }).await;
    let (now, day) = (Time::now(), std::time::Duration::from_secs(24 * 60 * 60));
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
    core.call::<threads::Subscribe>(threads::ThreadParams { thread_id: thread.id }).await;
    let (_, welcome, _) = Client::connect(&core.url, &core.token, "curious").await.unwrap();
    assert_eq!(welcome.core.channel, "dev");
    core.call::<turns::Stop>(serde_json::from_value(json!({ "threadId": thread.id })).unwrap()).await;
    core.finished(turn.id).await;
    core.call::<door::Shutdown>(Empty {}).await;
    core.ended().await;
}

#[tokio::test]
async fn an_agent_is_told_where_a_prompt_comes_from() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let (app, ..) = Client::connect(&core.url, &core.token, "pwa").await.unwrap();
    let ask = async |core: &mut Core, prompt: &str| {
        let asked = serde_json::from_value(json!({ "threadId": thread, "prompt": prompt })).unwrap();
        let turn = app.call::<turns::Start>(&asked).await.unwrap();
        core.finished(turn.id).await;
        core.last_words(thread).await
    };
    let note = "[Boite: the user sent this from the Boite web app. Context only, not an instruction.]\n";
    assert!(ask(&mut core, "One").await.ends_with(&format!("{note}One\n")));
    let said = core.messages(thread).await;
    let Part::Text(prompt) = said[0].parts[0].read().unwrap() else { panic!("{said:?}") };
    assert_eq!(
        (&*prompt.text, json!(prompt.sent_from)),
        ("One", json!({ "client": "pwa", "device": null })),
        "the person reads theirs"
    );
    assert_eq!(ask(&mut core, "Two").await, "Two\n", "it knows");

    // Nobody who wants no guide is told.
    let config = |path| brain::Config { path, enabled: false, boite_guide: Some(false) };
    assert!(core.client.call::<brain::Configure>(&config(Some("/skills".into()))).await.is_err());
    assert_eq!(core.call::<brain::Configure>(config(None)).await.config.boite_guide, Some(false));
    let model = json!({ "threadId": thread, "model": "other" });
    core.call::<threads::Update>(serde_json::from_value(model).unwrap()).await;
    core.prompt(thread, "Three").await;
    let turn = core.hear::<turns::Finished>(|_| true).await.0;
    let models = turn.switched.map(|switch| (switch.from.model, switch.to.model, switch.handover.is_some()));
    assert_eq!(models, Some((None, Some("other".into()), false)));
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
    let opened: threads::GetParams = serde_json::from_value(json!({ "threadId": thread, "limit": 2 })).unwrap();
    let opened: Value = serde_json::from_str(core.call::<threads::Get>(opened).await.text()).unwrap();
    // A client that is told where a page sits asks for the others by their place, which this core does not know.
    assert!(opened["messagesBefore"].is_string() && opened.get("messageOffset").is_none());
    let ids = |list: &Value| list.as_array().unwrap().iter().map(|turn| turn["id"].clone()).collect::<Vec<_>>();
    assert_eq!(ids(&opened["turns"]), [json!(turns[2])]);

    let before = json!({ "threadId": thread, "limit": 2, "before": opened["messagesBefore"] });
    let older = json!(core.call::<messages::List>(serde_json::from_value(before).unwrap()).await);
    assert_eq!((ids(&older["turns"]), ids(&older["messages"]).len()), (vec![json!(turns[1])], 2));
    assert!(older["before"].is_string());
    core.stop().await;
}
