//! A server at an address, for an agent that speaks to it as if it were there. What the agent asks goes on with what
//! opens the server, and what comes back is covered. So whatever the protocol grows, both have it: a stream that goes on
//! where it was cut, what a server asks for, a version without sessions.

use super::{
    cover::Cover,
    door::{LULL, failure, not_here},
    gmail,
    kept::kept,
    link::{
        LARGEST, Trouble, VERSIONS,
        address::{Address, SESSION, SILENCE, VERSION, kind, piece},
        lines::{Event, Events},
    },
    session::{deaf, greeting},
};
use crate::{
    App,
    server::{Body, reply, whole},
    token,
};
use api::{
    ThreadId, code,
    mcp::{Failure, Server},
};
use futures_util::stream::unfold;
use http_body_util::{BodyExt, Limited, StreamBody};
use hyper::{
    Method, Request, Response, StatusCode,
    body::{Frame, Incoming},
    header::{CACHE_CONTROL, CONTENT_TYPE, HeaderMap, HeaderValue},
};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::{
    sync::watch,
    time::{Instant, sleep, sleep_until},
};

/// What an agent says of the protocol, which its server has to hear.
const SAID: [&str; 4] = [VERSION, "last-event-id", "mcp-method", "mcp-name"];
const PARAMETER: &str = "mcp-param-";

/// The sessions of agents with servers at an address.
#[derive(Default)]
pub struct Visits(Mutex<Vec<Arc<Visit>>>);

pub struct Visit {
    pub thread: ThreadId,
    pub server: String,
    /// The name the agent has for it. The one of the server stays here.
    id: String,
    hello: Value,
    address: Mutex<Arc<Address>>,
}

impl Visits {
    /// Ends some sessions, there as here: a server that hears nothing may keep one for hours.
    pub fn end(&self, which: impl Fn(&Visit) -> bool) {
        let left = self.0.lock().extract_if(.., |visit| which(visit)).collect::<Vec<_>>();
        left.iter().for_each(|visit| visit.address.lock().leave());
    }

    /// Drops a session that its server does not know any more, or hears the end of from its agent.
    fn forget(&self, gone: &Arc<Visit>) {
        self.0.lock().retain(|visit| !Arc::ptr_eq(visit, gone));
    }

    fn find(&self, thread: ThreadId, server: &str, id: &str) -> Option<Arc<Visit>> {
        let is_it = |visit: &&Arc<Visit>| visit.thread == thread && visit.server == server && visit.id == id;
        self.0.lock().iter().find(is_it).cloned()
    }

    fn add(&self, visit: Visit) -> Arc<Visit> {
        let visit = Arc::new(visit);
        self.0.lock().push(visit.clone());
        visit
    }
}

/// What an agent sent.
struct Asked {
    method: Method,
    headers: HeaderMap,
    body: String,
    message: Value,
}

impl Asked {
    fn is_greeting(&self) -> bool {
        self.message["method"] == "initialize"
    }
}

pub async fn answer(app: &'static App, thread: ThreadId, server: Server, request: Request<Incoming>) -> Response<Body> {
    if ![Method::GET, Method::POST, Method::DELETE].contains(request.method()) {
        return not_here();
    }
    let (parts, body) = request.into_parts();
    let Ok(body) = Limited::new(body, LARGEST).collect().await else {
        return reply(StatusCode::PAYLOAD_TOO_LARGE, &json!({ "error": "This is too large." }));
    };
    let body = String::from_utf8_lossy(&body.to_bytes()).into_owned();
    let is_said = |name: &str| SAID.contains(&name) || name.starts_with(PARAMETER);
    let headers = parts.headers.iter().filter(|(name, _)| is_said(name.as_str()));
    let headers = headers.map(|(name, value)| (name.clone(), value.clone())).collect();
    let message = serde_json::from_str(&body).unwrap_or_default();
    let asked = Asked { method: parts.method, headers, body, message };
    let id = parts.headers.get(SESSION).and_then(|id| id.to_str().ok());
    let mut leave = Leave::new(app, thread, &server);
    let went = async {
        match id {
            Some(id) => again(app, (thread, &server, id), &asked).await,
            None => begin(app, thread, &server, &asked).await,
        }
    };
    let went = tokio::select! {
        went = went => went,
        () = leave.is_over(true) => Err(Trouble::Failed { why: None, status: Some(404), text: String::new() }),
    };
    match went {
        Ok((response, address, id)) => {
            let mut answer = come_back(&server, response, &address, &asked, leave).await;
            if let Some(id) = id.and_then(|id| id.parse().ok()) {
                answer.headers_mut().insert(SESSION, id);
            }
            answer
        }
        Err(trouble) => troubled(&trouble),
    }
}

type Went = Result<(Response<Incoming>, Arc<Address>, Option<String>), Trouble>;

/// Asks a server that gave no name to a session yet. It does so in its answer to a greeting, if it has any.
async fn begin(app: &'static App, thread: ThreadId, server: &Server, asked: &Asked) -> Went {
    let address = Arc::new(new(app, server));
    let response = address.send(asked.method.clone(), asked.body.clone(), asked.headers.clone()).await?;
    let name = response.headers().get(SESSION).and_then(|name| name.to_str().ok());
    let Some(name) = name.filter(|_| response.status().is_success()) else { return Ok((response, address, None)) };
    address.session.get_or_init(|| name.into());
    let visit = app.mcp.visits.add(Visit {
        thread,
        server: server.id.clone(),
        id: token::id::<32>(""),
        hello: asked.message["params"].clone(),
        address: Mutex::new(address.clone()),
    });
    Ok((response, address, Some(visit.id.clone())))
}

/// Asks in a session. One that the server does not know any more is begun again, and so is one that was begun with
/// another core: the agent goes on as if nothing had been.
async fn again(app: &'static App, (thread, server, id): (ThreadId, &Server, &str), asked: &Asked) -> Went {
    let send =
        async |address: &Address| address.send(asked.method.clone(), asked.body.clone(), asked.headers.clone()).await;
    let is_goodbye = asked.method == Method::DELETE;
    let visit = match app.mcp.visits.find(thread, &server.id, id) {
        Some(visit) => {
            let address = visit.address.lock().clone();
            if is_goodbye {
                app.mcp.visits.forget(&visit);
                return Ok((send(&address).await?, address, None));
            }
            let response = send(&address).await?;
            if response.status() != StatusCode::NOT_FOUND {
                if let Some(version) = response.headers().get(VERSION).and_then(|version| version.to_str().ok()) {
                    address.version.get_or_init(|| version.into());
                }
                return Ok((response, address, Some(id.into())));
            }
            visit
        }
        None if is_goodbye => return Err(Trouble::Failed { why: None, status: Some(404), text: String::new() }),
        None => {
            let version = asked.headers.get(VERSION).and_then(|version| version.to_str().ok());
            app.mcp.visits.add(Visit {
                thread,
                server: server.id.clone(),
                id: id.into(),
                hello: greeting(version.unwrap_or(VERSIONS[0])),
                address: Mutex::new(Arc::new(new(app, server))),
            })
        }
    };
    let address = Arc::new(new(app, server));
    if let Err(trouble) = address.greet(visit.hello.clone()).await {
        app.mcp.visits.forget(&visit);
        return Err(trouble);
    }
    *visit.address.lock() = address.clone();
    Ok((send(&address).await?, address, Some(id.into())))
}

fn new(app: &'static App, server: &Server) -> Address {
    Address::new(app, server, &app.mcp.safe.of(&server.id), Arc::new(|message| deaf(&message)))
}

/// Whether an agent still has a server as it was when it asked.
struct Leave {
    app: &'static App,
    thread: ThreadId,
    server: String,
    edition: u64,
    cuts: watch::Receiver<()>,
}

impl Leave {
    fn new(app: &'static App, thread: ThreadId, server: &Server) -> Self {
        // From before it is asked, for it may be turned off while it is.
        let cuts = app.mcp.cuts.subscribe();
        let edition = kept(app, &server.id).map_or(0, |kept| kept.edition);
        Self { app, thread, server: server.id.clone(), edition, cuts }
    }

    async fn is_over(&mut self, asked: bool) {
        while super::has(self.app, self.thread, &self.server, self.edition, asked) {
            if self.cuts.changed().await.is_err() {
                return;
            }
        }
    }
}

/// The answer of a server, as the agent gets it.
async fn come_back(
    server: &Server,
    response: Response<Incoming>,
    address: &Arc<Address>,
    asked: &Asked,
    leave: Leave,
) -> Response<Body> {
    let (status, kind) = (response.status(), kind(&response));
    let is_json = kind.starts_with("application/json");
    if !status.is_success() {
        if status == StatusCode::FORBIDDEN
            && asked.message["method"] == "tools/call"
            && let Some(why) = gmail::only_reads(server)
        {
            // The model reads why as the error of its tool, rather than a status that is tried again.
            let result = json!({ "content": [{ "type": "text", "text": why }], "isError": true });
            return reply(StatusCode::OK, &json!({ "jsonrpc": "2.0", "id": asked.message["id"], "result": result }));
        }
        // One of a newer version says in it which ones it speaks.
        if !(is_json && asked.method == Method::POST) {
            return said(status, &format!("The upstream MCP server returned HTTP {}", status.as_u16()));
        }
    }
    if asked.method == Method::DELETE || [StatusCode::ACCEPTED, StatusCode::NO_CONTENT].contains(&status) {
        return Response::builder().status(status).body(whole("")).expect("it has no header");
    }
    if is_json {
        let Ok(body) = Limited::new(response.into_body(), LARGEST).collect().await else {
            return said(StatusCode::BAD_GATEWAY, "Could not reach the upstream MCP server");
        };
        let body = String::from_utf8_lossy(&body.to_bytes()).into_owned();
        if asked.is_greeting() {
            learn(address, &body);
        }
        return typed(status, "application/json", whole(address.cover.wire(&body)));
    }
    if !kind.starts_with("text/event-stream") {
        return said(StatusCode::BAD_GATEWAY, "The upstream MCP server returned an unsupported content type");
    }
    let relay = Relay {
        address: address.clone(),
        body: response.into_body(),
        events: Events::default(),
        is_greeting: asked.is_greeting(),
        waits: asked.method == Method::POST,
        heard: Instant::now(),
        leave,
    };
    let events = unfold(Some(relay), async |relay| {
        let mut relay = relay?;
        let said = relay.next().await?;
        Some((Ok(Frame::data(said.into())), Some(relay)))
    });
    let mut answer = typed(status, "text/event-stream", BodyExt::boxed_unsync(StreamBody::new(events)));
    answer.headers_mut().insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    answer
}

/// A stream of a server on its way to an agent.
struct Relay {
    address: Arc<Address>,
    body: Incoming,
    events: Events,
    is_greeting: bool,
    /// The agent waits for an answer, so a server that is silent for too long is given up.
    waits: bool,
    heard: Instant,
    leave: Leave,
}

impl Relay {
    async fn next(&mut self) -> Option<String> {
        loop {
            if let Some(event) = self.events.next() {
                if let Some(data) = event.data.as_ref().filter(|_| self.is_greeting) {
                    learn(&self.address, data);
                }
                return Some(show(event, &self.address.cover));
            }
            let bytes = tokio::select! {
                bytes = piece(&mut self.body) => bytes?,
                () = self.leave.is_over(false) => return None,
                () = sleep_until(self.heard + SILENCE), if self.waits => return None,
                () = sleep(LULL) => return Some(": still there\n\n".into()),
            };
            self.heard = Instant::now();
            self.events.lines.push(&bytes).ok()?;
        }
    }
}

/// The version that a server chose in its answer to a greeting.
fn learn(address: &Address, answer: &str) {
    let answer = serde_json::from_str::<Value>(answer).unwrap_or_default();
    if let Some(version) = answer["result"]["protocolVersion"].as_str() {
        address.version.get_or_init(|| version.into());
    }
}

/// An event as it came, without the keys in it.
fn show(event: Event, cover: &Cover) -> String {
    let mut shown = String::new();
    for line in event.others {
        let is_plain = line.starts_with("retry:") || line.trim_end() == "event: message";
        shown += &if is_plain { line } else { cover.text(&line) };
        shown.push('\n');
    }
    for line in event.data.iter().flat_map(|data| cover.wire(data).lines().map(str::to_string).collect::<Vec<_>>()) {
        shown += &format!("data: {line}\n");
    }
    shown.push('\n');
    shown
}

/// Why there is no answer. Never a 401: the agent would begin a sign-in of its own with this core.
fn troubled(trouble: &Trouble) -> Response<Body> {
    match trouble {
        Trouble::Failed { why: Some(Failure::SignIn), text, .. } => said(StatusCode::SERVICE_UNAVAILABLE, text),
        Trouble::Failed { why: Some(Failure::Timeout), .. } => {
            said(StatusCode::GATEWAY_TIMEOUT, "The upstream MCP server timed out")
        }
        Trouble::Failed { status: Some(404), .. } => reply(
            StatusCode::NOT_FOUND,
            &failure(&Value::Null, code::UNAUTHORIZED.into(), "unknown or ended MCP session"),
        ),
        Trouble::Failed { status: Some(status), .. } => {
            let text = format!("The upstream MCP server returned HTTP {status}");
            said(StatusCode::from_u16(*status).unwrap_or(StatusCode::BAD_GATEWAY), &text)
        }
        _ => said(StatusCode::BAD_GATEWAY, "Could not reach the upstream MCP server"),
    }
}

fn said(status: StatusCode, text: &str) -> Response<Body> {
    typed(status, "text/plain; charset=utf-8", whole(text.to_string()))
}

fn typed(status: StatusCode, kind: &'static str, body: Body) -> Response<Body> {
    let mut answer = Response::new(body);
    *answer.status_mut() = status;
    answer.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static(kind));
    answer
}
