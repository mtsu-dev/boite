//! OpenCode 2 through its own server, which the test plays: its program says where that is, and leaves with its input.

use crate::core::{Core, Folder, PATIENCE, script, shown, soon};
use api::{
    ThreadId,
    messages::Decision,
    permissions,
    threads::Updated,
    turns::{RetryKind, Turn, TurnStatus},
};
use serde_json::{Value, json};
use std::{
    fs,
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{
        broadcast,
        mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    },
    time::timeout,
};

/// Keeps what it is configured with beside it, a line for each time it starts.
const PROGRAM: &str = r#"
echo $$ > "$0.pid"
printf '%s\n' "$OPENCODE_CONFIG_CONTENT" >> "$0.configs"
[ "$*" = "serve --stdio --port 0" ] || exit 2
echo '{"url":"ADDRESS"}'
exec cat > /dev/null"#;

struct Scene {
    folder: Folder,
    core: Core,
    thread: ThreadId,
    /// What is asked of the server that changes something: the last part of the address, and what comes with it.
    asked: UnboundedReceiver<(String, Value)>,
    events: broadcast::Sender<String>,
}

impl Scene {
    async fn open() -> Self {
        let folder = Folder::new();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        script(&folder.path().join("bin/opencode2"), &PROGRAM.replace("ADDRESS", &address));
        let ((ask, asked), (events, _)) = (unbounded_channel(), broadcast::channel(64));
        let (heard, is_read) = (events.clone(), Arc::new(AtomicBool::default()));
        host::task::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                host::task::spawn(serve(stream, ask.clone(), heard.clone(), is_read.clone()));
            }
        });
        let core = Core::start(&folder).await;
        core.keep_agents().await;
        let thread = core.thread_with(&folder, "opencode-v2").await.id;
        Self { folder, core, thread, asked, events }
    }

    /// Waits for a call to an address that ends so, and gives what came with it.
    async fn asked(&mut self, wanted: &str) -> Value {
        let wait = async {
            loop {
                let (part, body) = self.asked.recv().await.unwrap();
                if part == wanted {
                    return body;
                }
            }
        };
        timeout(PATIENCE, wait).await.unwrap_or_else(|_| panic!("nobody asked for {wanted}"))
    }

    async fn words(&mut self) -> String {
        self.asked("prompt").await["text"].as_str().unwrap().into()
    }

    /// An event of the conversation, unless it says that it is of another.
    fn says(&self, kind: &str, mut data: Value) {
        if data["sessionID"].is_null() {
            data["sessionID"] = json!("ses_1");
        }
        self.events.send(json!({ "type": kind, "data": data }).to_string()).unwrap();
    }

    fn speaks(&self, words: &str) {
        self.says("session.text.delta", json!({ "delta": words }));
    }

    fn counts(&self, input: u64, output: u64) {
        self.says("session.step.ended", json!({ "tokens": { "input": input, "output": output } }));
    }

    async fn prompts(&mut self, words: &str) -> Turn {
        let turn = self.core.prompt(self.thread, words).await;
        assert!(self.words().await.ends_with(words));
        turn
    }

    async fn ends(&mut self, turn: &Turn) -> Turn {
        self.says("session.execution.succeeded", json!({}));
        self.core.done(turn.id).await
    }

    /// Waits until the meter of the conversation shows this, or that nobody knows after a compaction.
    async fn meter(&mut self, tokens: Option<u64>) {
        let is_so = |row: &Updated| {
            let context = json!(shown(row).context);
            if tokens.is_none() { context["pending"] == true } else { json!(tokens) == context["tokens"] }
        };
        self.core.hear::<Updated>(is_so).await;
    }

    /// How much of the window each server was told to leave free.
    fn buffers(&self) -> Vec<Value> {
        let configs = fs::read_to_string(self.folder.path().join("bin/opencode2.configs")).unwrap();
        let configs = configs.lines().map(|line| serde_json::from_str::<Value>(line).unwrap());
        let buffer = |config: Value| {
            assert_eq!(config["experimental"]["background_compaction"], false, "the person says no, and so it is told");
            config["compaction"]["buffer"].clone()
        };
        configs.map(buffer).collect()
    }
}

/// As the real one, it has no model until it `is_read`: it says so once it was asked for them.
async fn serve(
    mut stream: TcpStream,
    asked: UnboundedSender<(String, Value)>,
    events: broadcast::Sender<String>,
    is_read: Arc<AtomicBool>,
) {
    static WORDS: AtomicU64 = AtomicU64::new(1);
    let mut head = vec![];
    while !head.ends_with(b"\r\n\r\n") {
        let Ok(byte) = stream.read_u8().await else { return };
        head.push(byte);
    }
    let head = String::from_utf8(head).unwrap().to_lowercase();
    assert!(head.contains("authorization: basic "), "{head}");
    let length = head.lines().find_map(|line| line.strip_prefix("content-length: ")?.parse().ok());
    let mut body = vec![0; length.unwrap_or(0)];
    stream.read_exact(&mut body).await.unwrap();
    let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let path = head.split(' ').nth(1).unwrap().split('?').next().unwrap();
    if path == "/api/event" {
        let mut heard = events.subscribe();
        let mut event = r#"{"type":"server.connected","data":{}}"#.to_string();
        let start = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n";
        if stream.write_all(start.as_bytes()).await.is_err() {
            return;
        }
        while stream.write_all(format!("data: {event}\n\n").as_bytes()).await.is_ok() {
            event = heard.recv().await.unwrap();
        }
        return;
    }
    let last = path.rsplit('/').next().unwrap();
    let say = |kind: &str, mut data: Value| {
        data["sessionID"] = json!("ses_1");
        events.send(json!({ "type": kind, "data": data }).to_string()).unwrap();
    };
    let session =
        json!({ "id": "ses_1", "cost": 1.5, "agent": "build", "model": { "providerID": "go", "id": "pickle" } });
    let answer = match last {
        "model" if !is_read.swap(true, Ordering::Relaxed) => {
            say("model.updated", json!({}));
            json!([])
        }
        "model" => json!([{ "providerID": "go", "id": "pickle", "name": "Pickle", "enabled": true,
            "variants": [{ "id": "high" }], "limit": { "context": 1_000_000 } }]),
        "default" => json!({ "providerID": "go", "id": "pickle" }),
        "agent" => json!([{ "id": "build", "name": "Build" }, { "id": "plan", "name": "Plan" }]),
        "command" => json!([]),
        "session" | "ses_1" => session,
        "prompt" => {
            let id = format!("msg_{}", WORDS.fetch_add(1, Ordering::Relaxed));
            say("session.inbox.delivered", json!({ "inboxID": id }));
            json!({ "id": id })
        }
        _ => json!({}),
    };
    asked.send((last.into(), body)).unwrap();
    if last == "interrupt" {
        say("session.execution.interrupted", json!({}));
    }
    let answer = json!({ "data": answer }).to_string();
    let answer = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{answer}", answer.len());
    let _ = stream.write_all(answer.as_bytes()).await;
}

#[tokio::test]
async fn words_reach_opencode_2_while_it_works_and_its_window_is_followed() {
    let mut scene = Scene::open().await;
    let limit = |tokens: u64| json!({ "autoCompact": { "tokens": tokens, "moments": [] } });
    scene.core.set(limit(200_000)).await;
    let turn = scene.prompts("hello").await;
    scene.speaks("I begin.");
    scene.core.writes().await;
    for more in ["first", "second"] {
        scene.core.steer(&turn, more).await;
        assert_eq!(scene.words().await, more);
    }
    scene.counts(25_000, 500);
    scene.meter(Some(25_500)).await;
    scene.says("session.compaction.started", json!({}));
    scene.says("session.compaction.ended", json!({}));
    scene.meter(None).await;
    scene.counts(4000, 200);
    scene.meter(Some(4200)).await;
    scene.speaks("All of it.");
    let turn = scene.ends(&turn).await;
    let usage = turn.usage.unwrap();
    assert_eq!((usage.input_tokens, usage.output_tokens), (29_000, 700));

    // Between two prompts it is followed as well.
    scene.says("session.compaction.ended", json!({}));
    scene.meter(None).await;
    scene.counts(3000, 100);
    scene.meter(Some(3100)).await;

    // How large the window is, it said itself: it was started again with the limit of the person before the first words.
    assert_eq!(scene.buffers(), [Value::Null, json!(800_000)]);
    let turn = scene.prompts("go on").await;
    // Another limit is for the prompt after.
    scene.core.set(limit(1_000_000)).await;
    scene.ends(&turn).await;
    assert_eq!(scene.buffers().len(), 2, "it stays from one prompt to the next");
    let turn = scene.prompts("and on").await;
    assert_eq!(scene.buffers()[2..], [Value::Null], "a limit that nothing reaches is none");
    scene.ends(&turn).await;
    scene.core.stop().await;
}

#[tokio::test]
async fn work_that_opencode_2_left_running_is_named_when_it_crashes() {
    let mut scene = Scene::open().await;
    let turn = scene.prompts("hello").await;
    let child = |id: &str, title: &str| json!({ "sessionID": id, "parentID": "ses_1", "title": title });
    let job = |id: &str, kind: &str, told: Value| {
        let mut info = json!({ "sessionID": "ses_1", "id": id, "kind": kind, "status": "running" });
        info.as_object_mut().unwrap().extend(told.as_object().unwrap().clone());
        json!({ "info": info })
    };
    scene.says("session.created", child("ses_2", "Review the async parser"));
    scene.says("session.execution.started", json!({ "sessionID": "ses_2" }));
    let told = json!({ "childSessionID": "ses_2", "description": "Review the async parser" });
    scene.says("experimental.job.updated", job("job_1", "subagent", told));
    scene.says("experimental.job.updated", job("job_2", "shell", json!({ "command": "Watch the build" })));
    scene.says("experimental.job.updated", job("job_3", "shell", json!({ "command": "Over already" })));
    scene.says("experimental.job.updated", job("job_3", "shell", json!({ "status": "completed" })));
    scene.says("session.created", child("ses_3", "Review the follow-up"));
    scene.says("session.execution.started", json!({ "sessionID": "ses_3" }));
    scene.speaks("They work.");
    scene.ends(&turn).await;
    soon("it is shown", async || scene.core.row(scene.thread).await.background_work.is_some()).await;

    // It lives as long as the bridge does, although nobody writes to it.
    let pid = fs::read_to_string(scene.folder.path().join("bin/opencode2.pid")).unwrap();
    assert!(Command::new("kill").args(["-9", pid.trim()]).status().unwrap().success());
    let told = scene.words().await;
    let lost = "Background work did not finish before the agent process exited: \"Review the follow-up\", \"Review the \
                async parser\", \"Watch the build\".";
    assert!(told.contains(lost), "{told}");
    scene.core.stop().await;
}

#[tokio::test]
async fn a_spent_quota_of_opencode_2_ends_the_turn_until_it_is_back() {
    let mut scene = Scene::open().await;
    let turn = scene.prompts("hello").await;
    let error = json!({ "type": "provider.rate-limit", "message": "Too many requests", "status": 429 });
    scene.says("session.retry.scheduled", json!({ "attempt": 2, "error": error }));
    scene.speaks("It passed.");
    scene.ends(&turn).await;

    let turn = scene.prompts("again").await;
    let message = "OpenCode Go usage limit reached (weekly, resets in 2d 18h).";
    let error =
        json!({ "type": "provider.rate-limit", "message": message, "status": 429, "retryAfterMs": 237_600_000 });
    scene.says("session.retry.scheduled", json!({ "attempt": 2, "error": error }));
    scene.asked("interrupt").await;
    let turn = scene.core.finished(turn.id).await;
    assert_eq!((turn.status, turn.error.as_deref()), (TurnStatus::Error, Some(message)));
    let retry = scene.core.row(scene.thread).await.retry.unwrap();
    assert_eq!(retry.kind, RetryKind::UsageLimit);
    let wait = json!(retry.resets_at).as_u64().unwrap() - json!(turn.finished_at).as_u64().unwrap();
    assert!((65 * 3_600_000..=66 * 3_600_000).contains(&wait), "{wait}");
    scene.core.stop().await;
}

#[tokio::test]
async fn a_subagent_of_opencode_2_asks_the_person_unless_all_is_allowed() {
    let mut scene = Scene::open().await;
    let asks = |scene: &Scene| {
        scene.says("session.created", json!({ "sessionID": "ses_2", "parentID": "ses_1", "title": "Look around" }));
        let metadata = json!({ "command": "git status" });
        let asked = json!({ "sessionID": "ses_2", "id": "per_1", "action": "shell", "metadata": metadata });
        scene.says("permission.asked", asked);
    };
    let turn = scene.prompts("hello").await;
    asks(&scene);
    assert_eq!(scene.core.decide(Decision::Allow).await.tool_name, "shell");
    assert_eq!(scene.asked("reply").await["decision"], "once");
    scene.ends(&turn).await;

    scene.core.change(scene.thread, json!({ "permissionMode": "yolo" })).await;
    scene.core.heard();
    let turn = scene.prompts("again").await;
    asks(&scene);
    assert_eq!(scene.asked("reply").await["decision"], "once");
    scene.ends(&turn).await;
    let asked = scene.core.heard().into_iter().filter(|told| told.is::<permissions::Requested>()).count();
    assert_eq!(asked, 0, "nobody was asked");
    scene.core.stop().await;
}
