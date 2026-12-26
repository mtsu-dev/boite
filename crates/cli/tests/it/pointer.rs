//! The mouse of a desktop, moved by a Dexter server that this test plays. The desktop and the program on it are real.
#![cfg(target_os = "linux")]

use crate::{
    core::{Core, Folder, holds, soon},
    desktop::is_here,
};
use api::{
    code,
    desktop::{End, Point, PointerKey, Run, Status, Stop},
    threads::Thread,
};
use hyper::{Request, Response, StatusCode, body::Incoming, server::conn::http1, service::service_fn};
use hyper_util::rt::TokioIo;
use serde::{
    Deserialize, Deserializer,
    de::{Error, Visitor},
};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    convert::Infallible,
    fmt,
    fs::{self, Permissions},
    os::unix::fs::PermissionsExt as _,
    path::Path,
    sync::{Arc, Mutex},
};
use tokio::net::TcpListener;
use yawc::{Frame, Options, WebSocket};

const KEY: &str = "test-key-0123456789";

/// One moment of the mouse: across and down as parts of the screen, both buttons, and the wheel.
type Row = [f64; 5];
/// What the model wants, and what the server says of it.
type Step = (Vec<Row>, &'static str);
const REST: Row = [0.25, 0.25, 0.0, 0.0, 0.0];
const PRESS: Row = [0.25, 0.25, 1.0, 0.0, 0.0];

/// What Boite said, where a kind of message has it.
#[derive(Clone, Debug, Deserialize)]
struct Said {
    r#type: String,
    protocol_version: Option<i64>,
    session_id: Option<String>,
    wanted: Option<Value>,
    text: Option<String>,
    frame: Option<Picture>,
    state: Option<Row>,
    #[serde(default)]
    request: bool,
}

#[derive(Clone, Debug)]
struct Picture(Vec<u8>);

impl<'de> Deserialize<'de> for Picture {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Bytes;
        impl Visitor<'_> for Bytes {
            type Value = Picture;

            fn expecting(&self, to: &mut fmt::Formatter) -> fmt::Result {
                to.write_str("bytes")
            }

            fn visit_bytes<E: Error>(self, bytes: &[u8]) -> Result<Picture, E> {
                Ok(Picture(bytes.into()))
            }
        }
        from.deserialize_bytes(Bytes)
    }
}

/// A server that answers each question with the next of its steps, and with nothing once there is none.
#[derive(Clone, Default)]
struct Dexter {
    url: String,
    steps: Arc<Mutex<VecDeque<Step>>>,
    heard: Arc<Mutex<Vec<Said>>>,
}

impl Dexter {
    async fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let dexter = Self { url: format!("ws://{}/ws", listener.local_addr().unwrap()), ..Self::default() };
        let own = dexter.clone();
        host::task::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let own = own.clone();
                let service = service_fn(move |request| {
                    let own = own.clone();
                    async move { Ok::<_, Infallible>(own.open(request)) }
                });
                host::task::spawn(
                    http1::Builder::new().serve_connection(TokioIo::new(stream), service).with_upgrades(),
                );
            }
        });
        dexter
    }

    fn open(&self, mut request: Request<Incoming>) -> Response<http_body_util::Empty<hyper::body::Bytes>> {
        if request.headers().get("authorization").is_none_or(|key| *key != format!("Bearer {KEY}")) {
            let refused = Response::builder().status(StatusCode::UNAUTHORIZED);
            return refused.body(http_body_util::Empty::new()).unwrap();
        }
        let (answer, socket) = WebSocket::upgrade_with_options(&mut request, Options::default()).unwrap();
        let own = self.clone();
        host::task::spawn(async move {
            let mut socket = socket.await.unwrap();
            while let Some(frame) = futures_util::StreamExt::next(&mut socket).await {
                let Ok(said) = rmp_serde::from_slice::<Said>(frame.payload()) else { break };
                own.heard.lock().unwrap().push(said.clone());
                if let Some(answer) = own.answer(&said, frame.payload()) {
                    let answer = rmp_serde::to_vec_named(&answer).unwrap();
                    let _ = futures_util::SinkExt::send(&mut socket, Frame::binary(answer)).await;
                }
            }
        });
        answer.map(|_| http_body_util::Empty::new())
    }

    fn answer(&self, said: &Said, whole: &[u8]) -> Option<Value> {
        #[derive(Deserialize)]
        struct Obs {
            frame_id: i64,
        }
        let mut answer = match said.r#type.as_str() {
            "config" => json!({
                "type": "server_config", "protocol_version": 106, "control_hz": 30,
                "image_schedule": {
                    "request_stride": 4, "images_per_request": 1, "image_stride": 1, "image_on_every_capture": true,
                },
                "play": { "button_threshold": 0.5, "cursor_deadzone": 0, "scroll_threshold": 0.5, "scroll_gain": 1 },
                "combine": { "name": "play_steps", "numbers": {} }, "allowed_features": [], "model": "dexter-fake",
            }),
            "view" => json!({ "type": "view_set", "capture": said.wanted }),
            "warmup" => json!({ "type": "warmup_done" }),
            "session_begin" => json!({ "type": "session_ready" }),
            "session_end" => json!({ "type": "session_ended" }),
            "obs" if said.request => {
                let (rows, status) = self.steps.lock().unwrap().pop_front()?;
                let saw = rmp_serde::from_slice::<Obs>(whole).unwrap().frame_id;
                json!({
                    "type": "actions", "rows": rows, "step_status": status, "inference_ms": 5,
                    "first_frame_id": saw + 1, "read_frame_id": saw,
                })
            }
            _ => return None,
        };
        if let Some(session) = &said.session_id {
            answer["session_id"] = json!(session);
        }
        Some(answer)
    }

    /// The next steps of the model, and what was said until now.
    fn next(&self, steps: impl IntoIterator<Item = Step>) -> Vec<Said> {
        *self.steps.lock().unwrap() = steps.into_iter().collect();
        std::mem::take(&mut *self.heard.lock().unwrap())
    }

    fn heard(&self) -> Vec<Said> {
        self.heard.lock().unwrap().clone()
    }

    async fn core(&self, folder: &Folder) -> (Core, Thread) {
        let core = Core::start(folder).await;
        core.set(json!({ "dexterPointer": true, "dexterPointerUrl": self.url })).await;
        assert!(core.ask::<PointerKey>(json!({ "key": KEY })).await.key_saved);
        let thread = core.thread(folder).await;
        (core, thread)
    }
}

fn is_down(said: &Said) -> bool {
    said.state.is_some_and(|state| state[2] == 1.0)
}

/// A program that ends with 7 once its button is pressed and let go. The button is most of it.
async fn button(core: &Core, thread: &Thread) {
    let big = ["-xrm", "*Fine.width: 700", "-xrm", "*Fine.height: 500"];
    let command = [&["xmessage", "-geometry", "+0+0"][..], &big, &["-buttons", "Fine:7", "Is it"]].concat();
    let asked = json!({ "threadId": thread.id, "command": command, "cwd": thread.cwd });
    assert_eq!(core.ask::<Run>(asked).await.app.exit_code, None);
}

async fn was_pressed(core: &Core, thread: &Thread) {
    soon("the button was pressed and let go", async || {
        let status = core.ask::<Status>(json!({ "threadId": thread.id })).await;
        status.session.unwrap().apps.last().unwrap().exit_code == Some(7)
    })
    .await;
}

#[tokio::test]
async fn an_agent_has_the_mouse_moved_until_a_button_is_pressed() {
    if !is_here(&["xmessage"]) {
        return;
    }
    let (folder, dexter) = (Folder::new(), Dexter::new().await);
    let (mut core, thread) = dexter.core(&folder).await;
    button(&core, &thread).await;
    dexter.next([(vec![REST; 4], "none"), (vec![PRESS, PRESS, REST, REST], "complete")]);
    let script = "boite desktop point 'Press the Fine button' --timeout 20\nboite desktop\n";
    fs::write(Path::new(&thread.cwd).join("script"), script).unwrap();
    core.turn(thread.id, "/run sh script").await;
    let said = core.last_words(thread.id).await;
    holds(&said, &["complete in ", " s, 2 model steps, ", " frames (dexter-fake)\n"]);
    holds(&said, &["point: Dexter server, key saved\n"]);
    was_pressed(&core, &thread).await;
    let status = core.ask::<Status>(json!({ "threadId": thread.id })).await.pointer.unwrap();
    assert_eq!((status.url.as_ref(), status.key_saved), (Some(&dexter.url), true), "its owner sees where it is");
    let status = serde_json::to_string(&status).unwrap();
    assert!(![said, status].concat().contains(KEY));

    let heard = dexter.next([(vec![PRESS, PRESS, REST, REST], "none")]);
    let kinds: Vec<_> = heard.iter().map(|said| said.r#type.as_str()).collect();
    assert_eq!(kinds[..6], ["config", "view", "warmup", "session_begin", "instruction", "obs"]);
    assert_eq!((kinds.last(), heard[0].protocol_version), (Some(&"session_end"), Some(106)));
    assert_eq!(heard[4].text.as_deref(), Some("Press the Fine button"));
    let picture = image::load_from_memory(&heard[5].frame.as_ref().unwrap().0).unwrap();
    assert_eq!((picture.width(), picture.height()), (1280, 800));
    let at = heard.iter().filter_map(|said| said.state).next_back().unwrap();
    assert_eq!(at[..2], [0.25, 0.25], "the display says where the mouse is");

    // What follows the two dashes is a text.
    let words = "/run boite desktop point --until release --timeout 20 -- Click --until --timeout";
    core.turn(thread.id, words).await;
    holds(&core.last_words(thread.id).await, &["released in ", " s, 1 model step, "]);
    assert_eq!(dexter.next([(vec![REST], "impossible")])[4].text.as_deref(), Some("Click --until --timeout"));
    let lines = ["Fly", "--timeout 0 Click", "--until later Click", "--timeout 5"]
        .map(|line| format!("/run boite desktop point {line}"));
    core.turn(thread.id, &lines.join("\n")).await;
    let expected = [
        "impossible in ",
        "the model found no way to do it here",
        "desktop point --timeout takes 1 to 120 seconds",
        "desktop point --until takes done",
        "desktop point needs an instruction, such as",
    ];
    holds(&core.last_words(thread.id).await, &expected);
    core.stop().await;
}

#[tokio::test]
async fn a_button_is_let_go_when_the_time_is_over_or_somebody_stops_it() {
    if !is_here(&["xmessage"]) {
        return;
    }
    let (folder, dexter) = (Folder::new(), Dexter::new().await);
    let (core, thread) = dexter.core(&folder).await;
    let asked = |seconds: u32| json!({ "threadId": thread.id, "instruction": "Hold it", "timeoutSeconds": seconds });
    button(&core, &thread).await;
    dexter.next([(vec![PRESS; 600], "none")]);
    assert_eq!(core.ask::<Point>(asked(3)).await.end, End::TimedOut);
    // Its program heard the button go down and up.
    was_pressed(&core, &thread).await;
    assert_eq!(dexter.next([(vec![PRESS; 600], "none")]).last().unwrap().r#type, "session_end");

    button(&core, &thread).await;
    let owner = async {
        soon("the button is down", async || dexter.heard().iter().any(is_down)).await;
        let second = core.refused::<Point>(asked(60)).await;
        assert!(second.message.contains("another point plays on this desktop"), "{}", second.message);
        core.set(json!({ "dexterPointer": false })).await;
    };
    let (done, ()) = tokio::join!(core.ask::<Point>(asked(60)), owner);
    assert_eq!(done.end, End::Stopped);
    was_pressed(&core, &thread).await;
    let off = core.refused::<Point>(asked(60)).await;
    assert!(off.message.contains("the Dexter pointer is off"), "{}", off.message);
    assert!(core.ask::<Status>(json!({ "threadId": thread.id })).await.pointer.is_none());

    // With its desktop, too.
    core.set(json!({ "dexterPointer": true })).await;
    button(&core, &thread).await;
    dexter.next([(vec![PRESS; 600], "none")]);
    let owner = async {
        soon("the button is down again", async || dexter.heard().iter().any(is_down)).await;
        assert!(core.ask::<Stop>(json!({ "threadId": thread.id })).await.stopped);
    };
    let (done, ()) = tokio::join!(core.ask::<Point>(asked(60)), owner);
    assert_eq!(done.end, End::Stopped);
    core.stop().await;
}

#[tokio::test]
async fn what_the_owner_can_mend_is_named_and_the_key_is_never_said() {
    if !is_here(&["xmessage"]) {
        return;
    }
    let (folder, dexter) = (Folder::new(), Dexter::new().await);
    let (core, thread) = dexter.core(&folder).await;
    let asked = json!({ "threadId": thread.id, "instruction": "Click OK" });
    let none = core.refused::<Point>(asked.clone()).await;
    assert!(none.message.starts_with("no desktop yet: boite desktop run <app>"), "{}", none.message);
    for (change, field) in [
        (json!({ "timeoutSeconds": 0 }), "timeoutSeconds"),
        (json!({ "timeoutSeconds": 121 }), "timeoutSeconds"),
        (json!({ "instruction": "Click\nOK" }), "instruction"),
        (json!({ "instruction": " " }), "instruction"),
    ] {
        let mut asked = asked.clone();
        asked.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        let wrong = core.refused::<Point>(asked).await;
        assert_eq!((wrong.code, &wrong.data.unwrap()["field"]), (code::INVALID_PARAMS, &json!(field)));
    }

    let file = folder.data().join("dexter-pointer-key.json");
    assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    let has_key = async || core.ask::<PointerKey>(json!({})).await.key_saved;
    assert!(has_key().await);
    fs::set_permissions(&file, Permissions::from_mode(0o644)).unwrap();
    assert!(!has_key().await, "others can read it");
    let bad = core.refused::<PointerKey>(json!({ "key": "has space" })).await;
    assert_eq!((bad.code, &bad.data.unwrap()["field"]), (code::INVALID_PARAMS, &json!("key")));

    button(&core, &thread).await;
    let mends = async |field: &str| {
        let refused = core.refused::<Point>(asked.clone()).await;
        assert_eq!(refused.data.as_ref().unwrap()["field"], field, "{}", refused.message);
        assert!(!refused.message.contains("another-key"), "{}", refused.message);
    };
    mends("key").await;
    assert!(core.ask::<PointerKey>(json!({ "key": "another-key" })).await.key_saved);
    mends("key").await;
    assert!(!core.ask::<PointerKey>(json!({ "key": null })).await.key_saved && !file.exists());
    let nobody = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap();
    core.set(json!({ "dexterPointerUrl": format!("ws://{nobody}/ws") })).await;
    mends("dexterPointerUrl").await;

    // A server whose model says nothing.
    core.set(json!({ "dexterPointerUrl": dexter.url })).await;
    core.ask::<PointerKey>(json!({ "key": KEY })).await;
    let silent = core.refused::<Point>(asked).await;
    assert!(silent.message.contains("the model gave no answer for 10 s"), "{}", silent.message);
    core.stop().await;
}
