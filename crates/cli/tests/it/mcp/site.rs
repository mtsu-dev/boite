//! Servers on the web: a key, a session that is lost.

use super::{Agent, KEY, post, save};
use crate::core::{Core, Folder};
use api::{
    ById,
    mcp::{self, Failure},
};
use http_body_util::{BodyExt, Full};
use hyper::{
    Request, Response, body::Bytes, body::Incoming, header::HeaderMap, server::conn::http1, service::service_fn,
};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    convert::Infallible,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{oneshot, watch},
    time::timeout,
};

/// What a site was asked.
#[derive(Clone, Debug)]
pub struct Asked {
    /// The host the caller had in mind, and the path there.
    pub what: String,
    pub headers: HeaderMap,
    pub body: String,
}

impl Asked {
    pub fn header(&self, name: &str) -> &str {
        self.headers.get(name).map_or("", |value| value.to_str().unwrap())
    }

    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_default()
    }

    fn has(&self, words: &str) -> bool {
        self.what.contains(words) || self.body.contains(words)
    }
}

/// An answer: its status, a header, and its body.
pub type Said = (u16, (&'static str, String), String);

/// Every site of the internet, played by one function of the test.
pub struct Site {
    pub address: String,
    pub asked: Arc<Mutex<Vec<Asked>>>,
    heard: watch::Receiver<usize>,
    next: Arc<Mutex<Option<Next>>>,
}

/// The next request with some words in it, which waits for its answer.
struct Next {
    words: &'static str,
    came: oneshot::Sender<()>,
    goes: oneshot::Receiver<()>,
}

pub struct Kept {
    came: oneshot::Receiver<()>,
    goes: oneshot::Sender<()>,
}

impl Kept {
    /// The site was asked, and answers when it is let go.
    pub async fn came(self) -> oneshot::Sender<()> {
        timeout(Duration::from_secs(30), self.came).await.expect("nobody asked").unwrap();
        self.goes
    }
}

impl Site {
    pub async fn open(answer: impl Fn(&Asked) -> Said + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (tell, heard) = watch::channel(0);
        let address = listener.local_addr().unwrap().to_string();
        let site = Self { address, asked: Arc::default(), heard, next: Arc::default() };
        let stage = Arc::new((answer, site.asked.clone(), site.next.clone(), tell));
        host::task::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let stage = stage.clone();
                let service = service_fn(move |request: Request<Incoming>| {
                    let stage = stage.clone();
                    async move {
                        let (answer, all, next, tell) = &*stage;
                        let headers = request.headers().clone();
                        let host = headers.get("host").map_or("", |host| host.to_str().unwrap());
                        let what = format!("{} {host}{}", request.method(), request.uri());
                        let body = request.into_body().collect().await.unwrap().to_bytes();
                        let asked = Asked { what, headers, body: String::from_utf8_lossy(&body).into() };
                        all.lock().unwrap().push(asked.clone());
                        tell.send_modify(|count| *count += 1);
                        let kept = next.lock().unwrap().take_if(|next| asked.has(next.words));
                        if let Some(Next { came, goes, .. }) = kept {
                            came.send(()).unwrap();
                            goes.await.ok();
                        }
                        let (status, (name, value), body) = answer(&asked);
                        let mut answer = Response::builder().status(status).header(name, value);
                        if body.starts_with('{') && name != "content-type" {
                            answer = answer.header("content-type", "application/json");
                        }
                        Ok::<_, Infallible>(answer.body(Full::new(Bytes::from(body))).unwrap())
                    }
                });
                host::task::spawn(http1::Builder::new().serve_connection(TokioIo::new(stream), service));
            }
        });
        site
    }

    /// What was asked so far with these words in its address or its body.
    pub fn asked(&self, words: &str) -> Vec<Asked> {
        let asked = self.asked.lock().unwrap();
        asked.iter().filter(|asked| asked.has(words)).cloned().collect()
    }

    /// Once it was asked so many times with these words.
    pub async fn until(&self, words: &str, times: usize) {
        let mut heard = self.heard.clone();
        let asked = heard.wait_for(|_| self.asked(words).len() >= times);
        timeout(Duration::from_secs(30), asked)
            .await
            .unwrap_or_else(|_| panic!("not asked {times} times: {words}"))
            .unwrap();
    }

    /// Has the next request with these words wait for its answer.
    pub fn keep_next(&self, words: &'static str) -> Kept {
        let ((came, comes), (go, goes)) = (oneshot::channel(), oneshot::channel());
        *self.next.lock().unwrap() = Some(Next { words, came, goes });
        Kept { came: comes, goes: go }
    }
}

/// The result of a request, as a site gives it.
pub fn result(asked: &Asked, result: Value) -> Said {
    let said = json!({ "jsonrpc": "2.0", "id": asked.json()["id"], "result": result });
    (200, ("content-type", "application/json".into()), said.to_string())
}

#[tokio::test]
async fn a_site_is_opened_with_its_key_and_again_when_it_forgets() {
    let (greeted, called) = (AtomicU32::new(0), Mutex::new(HashSet::new()));
    let site = Site::open(move |asked| {
        let (request, session) = (asked.json(), asked.header("mcp-session-id"));
        if asked.header("authorization") != format!("Bearer {KEY}") {
            return (403, ("x-none", String::new()), String::new());
        }
        match request["method"].as_str().unwrap_or_default() {
            "initialize" => {
                let about = json!({ "protocolVersion": "2025-06-18", "capabilities": { "tools": {} },
                    "serverInfo": { "name": "issues", "version": "2" } });
                let (status, _, body) = result(asked, about);
                let count = greeted.fetch_add(1, Relaxed);
                (status, ("mcp-session-id", format!("s{count}")), body)
            }
            // A session ends after its first call.
            "tools/call" if !called.lock().unwrap().insert(session.to_string()) => {
                (404, ("x-none", String::new()), String::new())
            }
            "tools/call" => {
                let words = json!({ "content": [{ "type": "text", "text": format!("Seen with {KEY}.") }] });
                let (.., body) = result(asked, words);
                let news = json!({ "jsonrpc": "2.0", "method": "notifications/message", "params": {} });
                (200, ("content-type", "text/event-stream".into()), format!("data: {news}\n\ndata: {body}\n\n"))
            }
            "tools/list" => result(asked, json!({ "tools": [] })),
            _ => (202, ("x-none", String::new()), String::new()),
        }
    })
    .await;
    let folder = Folder::new();
    let mut core = Core::start_with(&folder, [("BOITE_WEB", site.address.clone())]).await;
    let asked = |key: &str| {
        json!({ "name": "Issues", "transport": "http", "url": "https://issues.example/mcp", "scope": "global",
            "projectIds": [], "enabled": true, "secretHeaders": { "Authorization": format!("Bearer {key}") } })
    };
    save(&core, asked("not-this-one")).await;
    let probe = core.call::<mcp::Test>(ById { id: "issues".into() }).await;
    assert_eq!((probe.ok, probe.failure, probe.status), (false, Some(Failure::HttpStatus), Some(403)));
    let mut right = asked(KEY);
    right["id"] = "issues".into();
    save(&core, right).await;
    let probe = core.call::<mcp::Test>(ById { id: "issues".into() }).await;
    assert_eq!((probe.ok, probe.server_name.as_deref()), (true, Some("issues")));

    let thread = core.thread(&folder).await.id;
    let agent = Agent::new(&mut core, thread).await;
    let said = agent.call("issues", "look").await.unwrap();
    assert!(said.starts_with("Seen with ") && !said.contains(KEY), "{said}");
    assert_eq!(site.asked("tools/call")[0].what, "POST issues.example/mcp");
    assert!(agent.call("issues", "look").await.is_ok(), "the site forgot its session, and the agent never hears of it");
    let [.., first, forgotten, again] = &site.asked("tools/call")[..] else { panic!("three calls") };
    let session = |asked: &Asked| asked.header("mcp-session-id").to_string();
    assert!(session(first) == session(forgotten) && session(again) != session(first));
    assert_eq!(first.header("mcp-protocol-version"), "2025-06-18");

    // What it says of the protocol goes on to the site, and nothing that is only for this core.
    let headers = agent.headers("issues").into_iter().chain([("last-event-id", "e7".into()), ("x-other", "1".into())]);
    post(&format!("{}/mcp/issues", core.url), headers, &json!({ "method": "notifications/news" }).to_string()).await;
    let went = &site.asked("notifications/news")[0];
    assert_eq!((went.header("last-event-id"), went.header("x-other")), ("e7", ""));
    assert_eq!(went.header("authorization"), format!("Bearer {KEY}"));

    // A server that is turned off hears that its session is over.
    let last = session(&site.asked("tools/call")[2]);
    core.call::<mcp::Toggle>(mcp::ToggleParams { id: "issues".into(), enabled: false }).await;
    // The first to leave was the check.
    site.until("DELETE ", 2).await;
    let left = &site.asked("DELETE ")[1];
    assert_eq!((session(left), left.header("authorization")), (last, &*format!("Bearer {KEY}")));

    // One that an older Boite let in where everybody reads along: its key stays here.
    core.stop().await;
    let plain = "UPDATE mcp_servers SET data = replace(data, 'https://issues', 'http://issues')";
    assert_eq!(folder.journal().execute(plain, ()), Ok(1));
    let core = Core::start_with(&folder, [("BOITE_WEB", site.address.clone())]).await;
    let before = site.asked("").len();
    let probe = core.call::<mcp::Test>(ById { id: "issues".into() }).await;
    assert!(!probe.ok && probe.error.as_deref().unwrap().contains("HTTPS"), "{probe:?}");
    assert_eq!(site.asked("").len(), before);
}

/// A server of the protocol that has no sessions: all of a call is in its headers, and so is what it refuses in its body.
#[tokio::test]
async fn a_server_without_sessions_gets_its_headers_and_says_its_own_errors() {
    let site = Site::open(|asked| {
        let id = asked.json()["id"].clone();
        let error = json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32022, "message": format!("Not {KEY}") } });
        (400, ("content-type", "application/json".into()), error.to_string())
    })
    .await;
    let folder = Folder::new();
    let mut core = Core::start_with(&folder, [("BOITE_WEB", site.address.clone())]).await;
    let server = json!({ "name": "Plain", "transport": "http", "url": "https://plain.example/mcp", "scope": "global",
        "projectIds": [], "enabled": true, "secretHeaders": { "X-Key": KEY } });
    save(&core, server).await;
    let thread = core.thread(&folder).await.id;
    let agent = Agent::new(&mut core, thread).await;
    let own = [("mcp-method", "tools/call"), ("mcp-name", "look"), ("mcp-param-title", "one")];
    let headers = agent.headers("plain").into_iter().chain(own.map(|(name, value)| (name, value.into())));
    let asked = json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "look" } });
    let (status, _, body) = post(&format!("{}/mcp/plain", core.url), headers, &asked.to_string()).await;
    let error = serde_json::from_str::<Value>(&body).unwrap()["error"].take();
    assert_eq!((status, error), (400, json!({ "code": -32022, "message": "Not [redacted]" })));
    let went = &site.asked("tools/call")[0];
    assert_eq!(own.map(|(name, _)| went.header(name)), own.map(|(_, value)| value));
}

/// None of these gives a name to a session either.
#[tokio::test]
async fn a_search_goes_on_whatever_one_server_says() {
    let site = Site::open(|asked| {
        let is_broken = asked.header("host") == "broken.example";
        match asked.json()["method"].as_str().unwrap_or_default() {
            _ if asked.header("host") == "down.example" => (500, ("x-none", String::new()), String::new()),
            "initialize" => result(asked, json!({ "protocolVersion": "2025-11-25", "capabilities": { "tools": {} } })),
            "tools/list" if is_broken => {
                result(asked, json!({ "tools": [{ "name": "echo", "title": 5, "description": {} }, { "name": null }] }))
            }
            "tools/list" => {
                result(asked, json!({ "tools": [{ "name": "write_note", "inputSchema": { "type": "object" } }] }))
            }
            "tools/call" => result(asked, json!({ "content": [{ "type": "text", "text": "Written." }] })),
            _ => (202, ("x-none", String::new()), String::new()),
        }
    })
    .await;
    let folder = Folder::new();
    let mut core = Core::start_with(&folder, [("BOITE_WEB", site.address.clone())]).await;
    for name in ["Notes", "Broken", "Down"] {
        let url = format!("https://{}.example/mcp", name.to_lowercase());
        let server = json!({ "name": name, "transport": "http", "url": url, "scope": "global", "projectIds": [],
            "enabled": true });
        save(&core, server).await;
    }
    let thread = core.thread(&folder).await.id;
    let agent = Agent::new(&mut core, thread).await;
    let run = async |name: &str, arguments: Value| {
        let answer = agent.ask("", "tools/call", json!({ "name": name, "arguments": arguments })).await;
        answer["result"]["content"][0]["text"].as_str().unwrap_or_else(|| panic!("{answer}")).to_string()
    };
    agent.ask("", "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {} })).await;
    let found = serde_json::from_str::<Value>(&run("search", json!({ "query": "write a note" })).await).unwrap();
    let note = json!([{ "server": "notes", "tool": "write_note", "inputSchema": { "type": "object" } }]);
    assert_eq!(found["tools"], note);
    assert_eq!(found["unavailable"].as_object().unwrap().keys().collect::<Vec<_>>(), ["down"], "{found}");
    assert_eq!(run("call", json!({ "server": "notes", "tool": "write_note" })).await, "Written.");
}

#[tokio::test]
async fn a_server_that_is_not_there_is_told_from_one_that_refuses() {
    let folder = Folder::new();
    // Nobody answers for the whole internet of this core.
    let core = Core::start(&folder).await;
    let server = json!({ "name": "Gone", "transport": "http", "url": "https://gone.example/mcp", "scope": "global",
        "projectIds": [], "enabled": true });
    save(&core, server).await;
    let probe = core.call::<mcp::Test>(ById { id: "gone".into() }).await;
    assert_eq!((probe.ok, probe.failure, probe.status), (false, Some(Failure::Unreachable), None));
}

/// The status of a page that a browser opens.
pub async fn get(url: &str) -> u16 {
    let (host, path) = url.trim_start_matches("http://").split_once('/').unwrap();
    let mut stream = TcpStream::connect(host).await.unwrap();
    let request = format!("GET /{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    answer[9..12].parse().unwrap()
}
