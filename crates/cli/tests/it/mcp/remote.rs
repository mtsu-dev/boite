//! An agent from outside, which reaches a mochi over MCP.

use super::{
    KEY, post,
    site::{Site, get},
};
use crate::{
    core::{Core, Folder},
    mochis::{born, until},
};
use api::{remote, settings};

use serde_json::{Value, json};
use std::{fs, sync::Mutex};

/// An agent of somebody else, which has the address and the token of an access.
struct Outsider {
    url: String,
    token: String,
}

impl Outsider {
    async fn say(&self, message: Value) -> (u16, Value) {
        let headers = [("authorization", format!("Bearer {}", self.token))];
        let (status, _, body) = post(&self.url, headers, &message.to_string()).await;
        (status, serde_json::from_str(&body).unwrap_or_default())
    }

    /// What a tool answers, and whether it is an error.
    async fn call(&self, tool: &str, arguments: Value) -> (bool, Value) {
        let asked = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": tool, "arguments": arguments } });
        let result = self.say(asked).await.1["result"].take();
        (result["isError"] == true, result["structuredContent"].clone())
    }
}

/// An agent goes with its key, or stays with it: when the key cannot be erased, and when the core ends before it is.
async fn leaves_with_its_key(core: Core, folder: &Folder, bot: Outsider, old: &str, access: &str) {
    let (file, aside) = (folder.data().join("mcp.json"), folder.path().join("aside.json"));
    fs::rename(&file, &aside).unwrap();
    fs::create_dir(&file).unwrap();
    core.refused::<remote::Remove>(json!({ "accessId": access })).await;
    assert!(!bot.call("mochi_status", json!({})).await.0, "it is still let in");
    fs::remove_dir(&file).unwrap();
    core.ask::<remote::Remove>(json!({ "accessId": access })).await;
    assert_eq!(bot.say(json!({})).await.0, 404);
    let holds = || fs::read_to_string(&file).unwrap().contains(access);
    assert!(!holds());
    core.stop().await;
    // What was written last may still be in its log.
    let journal =
        ["boite.db", "boite.db-wal"].map(|name| fs::read(folder.data().join(name)).unwrap_or_default()).concat();
    let shows = |secret: &str| journal.windows(secret.len()).any(|part| part == secret.as_bytes());
    assert!(shows("Is there ink?") && ![KEY, old, &bot.token].into_iter().any(shows));
    // As if that core had ended before it erased the key.
    fs::copy(&aside, &file).unwrap();
    assert!(holds());
    Core::start(folder).await.stop().await;
    assert!(!holds(), "the next one erases it");
}

#[tokio::test]
async fn an_outside_agent_wakes_a_mochi_once_and_is_told_of_its_reply() {
    let site = Site::open({
        let first = Mutex::new(true);
        move |_| {
            let status = if std::mem::take(&mut *first.lock().unwrap()) { 503 } else { 200 };
            (status, ("x-hook", "1".into()), String::new())
        }
    });
    let (folder, site) = (Folder::new(), site.await);
    let web = [("BOITE_WEB", site.address.clone()), ("BOITE_REMOTE_NOTICE_ALLOWED_HOSTS", "127.0.0.1".into())];
    let mut core = Core::start_with(&folder, web).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let hook = format!("http://{}/hook", site.address);
    let draft = json!({ "agentId": id, "name": "Bot", "enabled": true, "notifyUrl": hook, "onReply": true,
        "notifyHeader": format!("X-Key: {KEY}") });
    let is_off = core.refused::<remote::Save>(json!({ "value": draft })).await.message;
    assert!(is_off.contains("Experiments"), "{is_off}");
    core.call::<settings::Set>(json!({ "remoteAccess": true }).as_object().unwrap().clone()).await;
    let remote::Saved { access, token } = core.ask::<remote::Save>(json!({ "value": draft })).await;
    let mut bot = Outsider { url: format!("{}{}", core.url, access.endpoint_path), token: "wrong".into() };
    assert_eq!(bot.say(json!({})).await.0, 401);
    bot.token = token.expect("it is told once");
    assert_eq!(get(&bot.url).await, 405);
    let listed = bot.say(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })).await.1;
    assert_eq!(listed["result"]["tools"].as_array().unwrap().len(), 3);

    for (wrong, status) in [
        (json!({ "id": 1, "method": 42 }), 400),
        (json!({ "id": null, "method": "ping" }), 400),
        (json!({ "id": 7, "result": {} }), 202),
    ] {
        let mut said = json!({ "jsonrpc": "2.0" });
        said.as_object_mut().unwrap().extend(wrong.as_object().unwrap().clone());
        assert_eq!(bot.say(said.clone()).await.0, status, "{said}");
    }

    let message = json!({ "message": "Is there ink?", "request_id": "one" });
    let started = json!({ "requestId": "one", "state": "started" });
    assert_eq!(bot.call("send_to_mochi", message.clone()).await, (false, started.clone()));
    assert_eq!(bot.call("send_to_mochi", message).await, (false, started), "it may ask again to be sure");
    assert!(bot.call("send_to_mochi", json!({ "message": "Another", "request_id": "one" })).await.0);
    // The first notice does not arrive, and goes out again.
    let is_told = |shown: &api::mochis::Snapshot| {
        shown.remote_accesses[0].last_notice.is_some_and(|last| last.outcome == remote::Went::Ok)
    };
    until(&mut core, is_told).await;
    let turns = "SELECT count(*) FROM parts WHERE head ->> 'displayText' = 'Remote access · Bot'";
    assert_eq!(folder.journal().query_row(turns, (), |row| row.get(0)), Ok(1), "it was woken once");
    let (_, read) = bot.call("read_mochi_replies", json!({ "after": "1" })).await;
    let reply = &read["items"][0];
    assert_eq!((&reply["requestId"], &reply["state"], &reply["cursor"]), (&json!("one"), &json!("done"), &json!("2")));
    let text = reply["text"].as_str().unwrap();
    assert!(text.contains("Bot (an outside agent") && text.ends_with("Is there ink?"), "{text}");
    let notices = site.asked("/hook");
    assert_eq!(notices.len(), 2);
    assert_eq!(notices[0].header("idempotency-key"), notices[1].header("idempotency-key"));
    assert_eq!((notices[1].header("x-key"), &notices[1].json()["event"]), (KEY, &json!("reply")));
    assert!(!notices[1].body.contains("ink"), "a notice says only that there is something to read");

    // The mochi leaves a note by itself.
    core.turn(thread, "/run boite mochi notice The printer is back").await;
    let (_, read) = bot.call("read_mochi_replies", json!({ "after": "2" })).await;
    assert_eq!(
        (&read["items"][0]["kind"], &read["items"][0]["text"]),
        (&json!("notice"), &json!("The printer is back")),
        "{}",
        core.last_words(thread).await
    );

    // What waits for a busy mochi ends when its person closes the door.
    core.prompt(thread, "/ask Ready?").await;
    let asked = core.hear::<api::questions::Asked>(|_| true).await.0;
    let two = json!({ "message": "Later", "request_id": "two" });
    assert_eq!(bot.call("send_to_mochi", two).await.1["state"], "queued");
    assert_eq!(bot.call("send_to_mochi", json!({ "message": "And this" })).await.1["state"], "busy");
    let mut change = json!({ "id": access.id, "expectedRevision": access.revision, "value": draft });
    change["value"]["enabled"] = json!(false);
    let closed = core.ask::<remote::Save>(change.clone()).await;
    assert!(closed.token.is_none() && closed.access.notify.has_header);
    assert_eq!(bot.say(json!({})).await.0, 404);
    let late = core.refused::<remote::Save>(change.clone()).await.data;
    let now = json!({ "kind": "remote", "id": access.id, "expectedRevision": closed.access.revision });
    assert_eq!(late, Some(now), "another window saved it since");
    change["expectedRevision"] = json!(closed.access.revision);
    change["value"]["enabled"] = json!(true);
    // A name that leads into a private network is not one of the internet.
    change["value"]["notifyUrl"] = json!("https://127.0.0.2/hook");
    core.ask::<remote::Save>(change).await;
    let two = bot.call("mochi_status", json!({})).await.1["requests"][1].take();
    assert_eq!(two, json!({ "requestId": "two", "state": "failed" }));
    let tried = core.ask::<remote::Try>(json!({ "accessId": access.id })).await.outcome;
    assert_eq!((tried.outcome, tried.status), (remote::Went::Refused, None));
    core.reply(&asked, "yes").await;

    let old = bot.token;
    bot.token = core.ask::<remote::Rotate>(json!({ "accessId": access.id })).await.token;
    assert_eq!(Outsider { url: bot.url.clone(), token: old.clone() }.say(json!({})).await.0, 401);

    leaves_with_its_key(core, &folder, bot, &old, access.id.as_str()).await;
}
