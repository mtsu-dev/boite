//! What leaves a machine about the use of Boite, with a relay that this test plays.

use crate::{
    core::{Core, Folder},
    devices::posted,
};
use api::{
    Empty, code,
    telemetry::{Choice, Configure, Export, Get, Mode, RetryForget, State},
};
use serde_json::{Value, json};
use std::{
    fs,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::SeqCst},
    },
};
use tokio::{io::AsyncWriteExt, net::TcpListener};

/// Notes what it is told, and refuses it while it is `down`.
#[derive(Default)]
struct Relay {
    told: Mutex<Vec<(String, Value)>>,
    down: AtomicBool,
    address: String,
}

impl Relay {
    async fn open() -> Arc<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let relay = Arc::new(Self { address: listener.local_addr().unwrap().to_string(), ..Self::default() });
        let playing = relay.clone();
        host::task::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let (head, body) = posted(&mut stream).await;
                assert!(head.to_lowercase().contains("user-agent: boite/"), "{head}");
                let path = head.split(' ').nth(1).unwrap().to_string();
                playing.told.lock().unwrap().push((path, serde_json::from_slice(&body).unwrap()));
                let status = if playing.down.load(SeqCst) { "502 Bad Gateway" } else { "200 OK" };
                let answer = r#"{"events":[]}"#;
                let answer = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{answer}", answer.len());
                let _ = stream.write_all(answer.as_bytes()).await;
            }
        });
        relay
    }

    async fn core(&self, folder: &Folder) -> Core {
        let policy = folder.path().join("policy.json").to_string_lossy().into_owned();
        let relay = "https://relay.example/".to_string();
        let env = [("BOITE_TELEMETRY_URL", relay), ("BOITE_WEB", self.address.clone()), ("BOITE_POLICY_FILE", policy)];
        Core::start_with(folder, env).await
    }

    /// Everything since the last time this was asked.
    fn told(&self) -> Vec<(String, Value)> {
        std::mem::take(&mut self.told.lock().unwrap())
    }
}

fn names(events: &Value) -> Vec<&str> {
    events["events"].as_array().unwrap().iter().map(|event| event["name"].as_str().unwrap()).collect()
}

async fn choose(core: &Core, mode: Mode, count_choice: bool) -> State {
    core.call::<Configure>(Choice { mode, count_choice }).await
}

/// Has it send what waits, which it does by itself some moments later.
async fn send(core: &Core) -> State {
    core.call::<RetryForget>(Empty {}).await
}

#[tokio::test]
async fn nothing_is_told_before_the_owner_agrees_and_no_words_of_theirs_ever() {
    let (folder, relay) = (Folder::new(), Relay::open().await);
    let core = relay.core(&folder).await;
    let undecided = State { mode: Mode::Off, configured: true, pending_deletion: false, undecided: true };
    assert_eq!(core.call::<Get>(Empty {}).await, undecided);
    let thread = core.thread(&folder).await;
    assert_eq!(send(&core).await, undecided);
    core.stop().await;
    assert!(relay.told().is_empty() && !folder.data().join("telemetry.json").exists());

    let mut core = relay.core(&folder).await;
    let state = choose(&core, Mode::Basic, true).await;
    assert_eq!(state, State { mode: Mode::Basic, undecided: false, ..undecided });
    core.subscribe(thread.id).await;
    core.turn(thread.id, "words of theirs").await;
    core.thread_with(&folder, "echo").await;
    send(&core).await;
    let told = relay.told();
    let [(consent, choice), (track, events)] = &told[..] else { panic!("{told:?}") };
    assert_eq!((&**consent, &**track, &choice["mode"]), ("/consent", "/track", &json!("basic")));
    assert_eq!((choice.as_object().unwrap().len(), &events["mode"]), (2, &json!("A")));
    assert_ne!(choice["receipt_id"], events["anonymous_id"]);
    assert_eq!(names(events), ["first_run", "app_launched", "ping", "turn_finished", "thread_spawned"]);
    let turn = events["events"][3].as_object().unwrap();
    let mut fields: Vec<_> = turn.keys().map(String::as_str).collect();
    fields.sort_unstable();
    let known = ["app_version", "arch", "client_ts", "duration_ms", "name", "os", "os_version", "outcome", "provider"];
    assert_eq!(fields, [&known[..], &["uuid"]].concat());
    assert_eq!((&turn["provider"], &turn["outcome"]), (&json!("other"), &json!("done")));

    // More of each turn, once that is agreed to, and never under the same id.
    choose(&core, Mode::Enhanced, false).await;
    core.turn(thread.id, "words of theirs").await;
    core.call::<Export>(Empty {}).await;
    let told = relay.told();
    let [(_, events), (export, asked)] = &told[..] else { panic!("{told:?}") };
    assert_eq!((&events["mode"], &**export, &events["install_id"]), (&json!("B"), "/export", &asked["install_id"]));
    let turn = events["events"].as_array().unwrap().iter().find(|event| event["name"] == "turn_finished").unwrap();
    assert_eq!(
        (&turn["model"], &turn["operation"], &turn["speed"]),
        (&json!("other"), &json!("prompt"), &json!("default"))
    );
    core.stop().await;
    let last = relay.told();
    assert_eq!(names(&last.last().unwrap().1), ["session_ended"]);
    let all = json!([told, last]).to_string();
    for secret in ["words", "project", &thread.id.to_string(), "echo"] {
        assert!(!all.replace("project_added", "").contains(secret), "{secret}: {all}");
    }
}

#[tokio::test]
async fn whoever_changes_their_mind_is_forgotten_even_by_a_relay_that_was_down() {
    let (folder, relay) = (Folder::new(), Relay::open().await);
    let core = relay.core(&folder).await;
    choose(&core, Mode::Enhanced, false).await;
    send(&core).await;
    let id = relay.told()[0].1["install_id"].clone();
    relay.down.store(true, SeqCst);
    assert!(choose(&core, Mode::Off, true).await.pending_deletion);
    let pending = core.client.call::<RetryForget>(&Empty {}).await.unwrap_err();
    assert_eq!(pending.code, code::UNAVAILABLE);
    let told = relay.told();
    assert_eq!(told, [("/forget".to_string(), json!({ "install_id": id }))]);
    // Whoever agrees again is somebody else, and nothing is told of them before the first is forgotten.
    choose(&core, Mode::Enhanced, false).await;
    core.client.call::<RetryForget>(&Empty {}).await.unwrap_err();
    assert!(relay.told().iter().all(|(path, _)| path == "/forget"));
    core.stop().await;

    relay.told();
    relay.down.store(false, SeqCst);
    let core = relay.core(&folder).await;
    assert!(core.call::<Get>(Empty {}).await.pending_deletion);
    assert!(!send(&core).await.pending_deletion);
    let told = relay.told();
    assert_eq!((&*told[0].0, &told[0].1["install_id"], &*told[1].0), ("/forget", &id, "/track"));
    assert_ne!(told[1].1["install_id"], id);

    // The administrator has the last word, on what goes out as on what may be chosen.
    fs::write(folder.path().join("policy.json"), r#"{ "analytics": "off" }"#).unwrap();
    let refused = core.client.call::<Configure>(&Choice { mode: Mode::Basic, count_choice: true }).await.unwrap_err();
    assert!(refused.message.starts_with("Usage analytics (mode basic): blocked by your"), "{}", refused.message);
    assert_eq!(refused.data.unwrap()["policy"], "analytics");
    core.call::<api::policy::Get>(Empty {}).await;
    assert_eq!(core.call::<Get>(Empty {}).await.mode, Mode::Off);
    core.stop().await;
    assert!(relay.told().is_empty());

    // What it cannot read may name what is still to be deleted, so it stays as it is and nothing is told.
    let file = folder.data().join("telemetry.json");
    fs::write(&file, r#"{"forget":["#).unwrap();
    fs::remove_file(folder.path().join("policy.json")).unwrap();
    let core = relay.core(&folder).await;
    let lost = core.client.call::<Configure>(&Choice { mode: Mode::Basic, count_choice: true }).await.unwrap_err();
    assert!(lost.message.contains("telemetry.json: cannot load consent"), "{}", lost.message);
    core.stop().await;
    assert_eq!(fs::read_to_string(&file).unwrap(), r#"{"forget":["#);
    assert!(relay.told().is_empty());
}
