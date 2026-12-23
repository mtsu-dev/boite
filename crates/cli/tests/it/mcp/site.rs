//! Servers on the web: a key, a session that is lost, a sign-in.

use super::{Agent, KEY, save};
use crate::core::{Core, Folder};
use api::{
    ById,
    mcp::{self, Failure, SignInState},
};
use http_body_util::{BodyExt, Full};
use hyper::{
    Request, Response, body::Bytes, body::Incoming, header::HeaderMap, server::conn::http1, service::service_fn,
};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use std::{
    convert::Infallible,
    sync::{Arc, Mutex},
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
        tokio::spawn(async move {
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
                        let answer = Response::builder().status(status).header(name, value);
                        Ok::<_, Infallible>(answer.body(Full::new(Bytes::from(body))).unwrap())
                    }
                });
                tokio::spawn(http1::Builder::new().serve_connection(TokioIo::new(stream), service));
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
    let site = Site::open(|asked| {
        let (request, session) = (asked.json(), asked.header("mcp-session-id"));
        if asked.header("authorization") != format!("Bearer {KEY}") {
            return (403, ("x-none", String::new()), String::new());
        }
        match request["method"].as_str().unwrap_or_default() {
            "initialize" => {
                let about = json!({ "protocolVersion": "2025-06-18", "capabilities": { "tools": {} },
                    "serverInfo": { "name": "issues", "version": "2" } });
                let (status, _, body) = result(asked, about);
                (status, ("mcp-session-id", asked.header("x-session").to_string() + "s1"), body)
            }
            // The first session ends after its first call.
            "tools/call" if session == "s1" => {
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
}

/// A server where one signs in, at any host: `old.example` does not register its clients by itself.
fn guarded(asked: &Asked, good: &Mutex<String>) -> Said {
    let host = asked.header("host");
    let json = |status, body: Value| (status, ("content-type", "application/json".into()), body.to_string());
    let form = |field: &str| asked.body.split('&').any(|part| part == field);
    match asked.what.split_once(host).unwrap().1 {
        "/about" => json(
            200,
            json!({ "resource": format!("https://{host}/mcp"), "scopes_supported": ["read"],
            "authorization_servers": [format!("https://{host}")] }),
        ),
        "/.well-known/oauth-authorization-server" => {
            let at = |path: &str| format!("https://{host}/{path}");
            let mut desk = json!({ "issuer": format!("https://{host}"), "authorization_endpoint": at("in"),
                "token_endpoint": at("token"), "code_challenge_methods_supported": ["S256"],
                "authorization_response_iss_parameter_supported": true });
            if host != "old.example" {
                desk["registration_endpoint"] = at("register").into();
            }
            json(200, desk)
        }
        "/register" => json(201, json!({ "client_id": "boite-1", "token_endpoint_auth_method": "none" })),
        "/token" if form("grant_type=authorization_code") => {
            // It ends too soon to be used.
            json(200, json!({ "access_token": "access-zero", "refresh_token": "renew-zero", "expires_in": 30 }))
        }
        "/token" => {
            let mut good = good.lock().unwrap();
            if *good == "access-gone" {
                return json(400, json!({ "error": "invalid_grant" }));
            }
            *good = if *good == "access-one" { "access-two" } else { "access-one" }.into();
            json(200, json!({ "access_token": *good, "expires_in": 3600 }))
        }
        "/mcp" if asked.header("authorization") != format!("Bearer {}", good.lock().unwrap()) => {
            let about = format!("Bearer resource_metadata=\"https://{host}/about\", scope=\"read write\"");
            (401, ("www-authenticate", about), String::new())
        }
        "/mcp" if asked.json()["method"] == "initialize" => {
            let about = json!({ "protocolVersion": "2025-11-25", "capabilities": { "tools": {} } });
            result(asked, about)
        }
        "/mcp" if asked.json()["method"] == "tools/call" => {
            result(asked, json!({ "content": [{ "type": "text", "text": asked.header("authorization") }] }))
        }
        _ => json(202, Value::Null),
    }
}

#[tokio::test]
async fn a_person_signs_in_and_the_token_is_renewed_once_for_all() {
    let good = Arc::new(Mutex::new(String::new()));
    let takes = good.clone();
    let site = Site::open(move |asked| guarded(asked, &takes)).await;
    let folder = Folder::new();
    let mut core = Core::start_with(&folder, [("BOITE_WEB", site.address.clone())]).await;
    let asked = |name: &str| {
        json!({ "name": name, "transport": "http", "url": format!("https://{name}.example/mcp"), "scope": "global",
            "projectIds": [], "enabled": true, "oauth": {} })
    };
    save(&core, asked("mail")).await;
    let thread = core.thread(&folder).await.id;
    let agent = Agent::new(&mut core, thread).await;
    assert!(agent.call("mail", "look").await.unwrap_err().contains("not for this conversation"), "not signed in yet");

    let start = |id: &str, client| mcp::StartParams { id: id.into(), client };
    let open = core.call::<mcp::Start>(start("mail", None)).await;
    let page = open.url.unwrap();
    assert!(page.starts_with("https://mail.example/in?response_type=code&client_id=boite-1&"), "{page}");
    assert!(page.contains("&scope=read%20write") && page.contains("&code_challenge_method=S256&"), "{page}");
    let state = page.split_once("&state=").unwrap().1.split('&').next().unwrap();
    let back = |state: &str| {
        format!("{}?code=c&state={state}&iss=https%3A%2F%2Fmail.example", open.redirect_uri.as_deref().unwrap())
    };
    assert_eq!(get(&back("made-up")).await, 404);
    assert_eq!(get(&back(state)).await, 200);
    assert_eq!(get(&back(state)).await, 404, "a code is good once");
    let verifier = &site.asked("grant_type=authorization_code")[0].body;
    assert!(verifier.contains("code_verifier=") && verifier.contains("resource=https%3A%2F%2Fmail.example%2Fmcp"));

    // What it was given ends in half a minute. Both calls find it so.
    let (one, two) = tokio::join!(agent.call("mail", "look"), agent.call("mail", "look"));
    for said in [one.unwrap(), two.unwrap()] {
        assert!(said.starts_with("Bearer ") && !said.contains("access-one"), "{said}");
    }
    let renewals = |token: &str| site.asked(&format!("refresh_token={token}")).len();
    assert_eq!(renewals("renew-zero"), 1);
    // The server takes it no more, whatever it said about its end.
    *good.lock().unwrap() = "another".into();
    assert!(agent.call("mail", "look").await.is_ok());
    assert_eq!(renewals("renew-zero"), 2, "a token that renews is kept until there is another");
    *good.lock().unwrap() = "access-gone".into();
    assert!(agent.call("mail", "look").await.unwrap_err().starts_with("Nobody is signed in there any more"));
    let standing = core.call::<mcp::Standing>(ById { id: "mail".into() }).await;
    assert_eq!(standing.state, SignInState::Reconnect);
    let runs = "SELECT count(*) FROM documents WHERE data LIKE '%access-%' OR data LIKE '%renew-zero%'";
    assert_eq!(folder.journal().query_row(runs, (), |row| row.get(0)), Ok(0));

    // Another one wants a client that the person made, and the page ends on another device.
    save(&core, asked("old")).await;
    let needs = core.call::<mcp::Start>(start("old", None)).await;
    assert_eq!((needs.needs_client, needs.state), (Some(true), SignInState::Disconnected));
    let own = mcp::Client { id: "mine".into(), secret: Some("hush-hush-1234".into()) };
    let page = core.call::<mcp::Start>(start("old", Some(own))).await.url.unwrap();
    let state = page.split_once("&state=").unwrap().1.split('&').next().unwrap();
    let callback = |issuer: &str| format!("http://127.0.0.1:1/callback?code=c&state={state}&iss=https://{issuer}");
    let params = mcp::CompleteParams { id: "old".into(), callback: callback("old.example") };
    let standing = core.call::<mcp::Complete>(params).await;
    assert_eq!(standing.state, SignInState::Connected, "{:?}", standing.error);
    assert!(site.asked("old.example/token")[0].header("authorization").starts_with("Basic "));
    let left = core.call::<mcp::Disconnect>(ById { id: "old".into() }).await;
    assert_eq!(left.state, SignInState::Disconnected);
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
