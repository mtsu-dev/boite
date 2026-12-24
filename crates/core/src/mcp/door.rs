//! Where the agents of this machine reach their servers. What an agent may ask is read from the journal each time. A
//! server at an address is [passed](super::pass) on to, and one that is a program has a [session](super::session) here.

use super::{
    Kept,
    link::{Answer, LARGEST, Trouble, VERSIONS, address::SESSION},
    may_have_any, of, own, pass, search,
    session::Session,
    within_reach,
};
use crate::{
    App, protected,
    server::{Body, reply, whole},
    store::Document as _,
    turns::prepared,
};
use agents::rpc::Fault;
use api::{
    ThreadId, code,
    mcp::{Server, Way},
    threads::Thread,
};
use futures_util::{FutureExt, future::BoxFuture, stream::unfold};
use http_body_util::{BodyExt, Limited, StreamBody};
use hyper::{
    Method, Request, Response, StatusCode,
    body::{Frame, Incoming},
    header::{ALLOW, CACHE_CONTROL, CONTENT_TYPE, HeaderMap, HeaderValue},
};
use serde_json::{Value, json};
use std::{pin::pin, sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc::UnboundedReceiver, oneshot},
    time::sleep,
};

pub const ROUTE: &str = "/mcp";
/// How long a client hears nothing before it is told that somebody is still there. Some give up after five minutes.
pub const LULL: Duration = Duration::from_secs(60);

pub fn is_here(path: &str) -> bool {
    path.strip_prefix(ROUTE).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Answers a request of the agent of a conversation.
pub async fn answer(app: &'static App, thread: ThreadId, request: Request<Incoming>) -> Response<Body> {
    let entry = request.uri().path()[ROUTE.len()..].trim_matches('/').to_string();
    let found = app.read(|view| {
        let thread = prepared::conversation(app, view, thread)?;
        // An agent may still have a server where nobody is signed in any more, and is told that when it asks.
        let servers = if entry.is_empty() { of(app, view, &thread) } else { within_reach(view, &thread) }?;
        let edition = Kept::of(view, entry.clone())?.edition;
        Ok((thread.clone(), servers, edition, may_have_any(view, &thread)?))
    });
    let Ok((thread, mut servers, edition, may)) = found else {
        return refused(StatusCode::NOT_FOUND, code::NOT_FOUND, "This conversation is gone.");
    };
    if protected::is_here(&entry) {
        servers = vec![];
    } else if !entry.is_empty() {
        let server = servers.into_iter().find(|server| server.id == entry);
        let Some(server) = server.or_else(|| own::of(app, &thread, &entry).filter(|_| may)) else {
            let why = format!("The MCP server {entry} is turned off, or not for this conversation.");
            return refused(StatusCode::NOT_FOUND, code::UNAUTHORIZED, &why);
        };
        if matches!(server.way, Way::Http { .. }) {
            return pass::answer(app, thread.id, server, request).await;
        }
        servers = vec![server];
    }
    let door = Door { app, thread, entry, edition, servers };
    match *request.method() {
        Method::POST => door.hear(request).await,
        Method::GET => match door.session(request.headers()).filter(|session| door.goes_on(session)) {
            Some(session) => stream(&session, None, session.listen()),
            None => gone(),
        },
        Method::DELETE => {
            if let Some(gone) = door.session(request.headers()) {
                app.mcp.sessions.end(|session| std::ptr::eq(session, &*gone));
            }
            Response::builder().status(StatusCode::NO_CONTENT).body(whole("")).expect("it has no header")
        }
        _ => not_here(),
    }
}

/// The answer in a session that ended. A client begins another one.
pub fn gone() -> Response<Body> {
    refused(StatusCode::NOT_FOUND, code::UNAUTHORIZED, "unknown or ended MCP session")
}

/// The answer to a method that a server does not have.
pub fn not_here() -> Response<Body> {
    let mut answer = reply(StatusCode::METHOD_NOT_ALLOWED, &json!({ "error": "method not allowed" }));
    answer.headers_mut().insert(ALLOW, HeaderValue::from_static("GET, POST, DELETE"));
    answer
}

/// The message of a request, or the status, the code and the words of what is wrong with it.
pub async fn message(request: Request<Incoming>, largest: usize) -> Result<Value, (StatusCode, i32, &'static str)> {
    let Ok(body) = Limited::new(request.into_body(), largest).collect().await else {
        return Err((StatusCode::PAYLOAD_TOO_LARGE, code::INVALID_REQUEST, "This is too large."));
    };
    match serde_json::from_slice::<Value>(&body.to_bytes()) {
        Ok(message) if message.is_object() => Ok(message),
        Ok(_) => Err((StatusCode::BAD_REQUEST, code::INVALID_REQUEST, "One message at a time.")),
        Err(_) => Err((StatusCode::BAD_REQUEST, code::PARSE, "This is no JSON.")),
    }
}

/// The answer to a request that asks nothing this door can name.
pub fn refused(status: StatusCode, code: i32, why: &str) -> Response<Body> {
    reply(status, &failure(&Value::Null, code.into(), why))
}

/// One entry of an agent: a server that is a program, the search over all of them, or our own for a
/// [closed room](protected), which is no server.
struct Door {
    app: &'static App,
    thread: Thread,
    entry: String,
    edition: u64,
    servers: Vec<Server>,
}

impl Door {
    fn session(&self, headers: &HeaderMap) -> Option<Arc<Session>> {
        self.app.mcp.sessions.find(self.thread.id, &self.entry, &named(headers))
    }

    fn goes_on(&self, session: &Session) -> bool {
        !session.is_over() && session.edition == self.edition
    }

    async fn hear(self, request: Request<Incoming>) -> Response<Body> {
        let headers = request.headers().clone();
        let mut message = match message(request, LARGEST).await {
            Ok(message) => message,
            Err((status, code, why)) => return refused(status, code, why),
        };
        let (id, method) = (message["id"].clone(), message["method"].as_str().unwrap_or_default().to_string());
        if method == "server/discover" {
            // The handshake of the version without sessions. The client falls back to the one with them.
            return reply(StatusCode::OK, &failure(&id, code::UNKNOWN_METHOD.into(), "Method not found"));
        }
        let place = (self.thread.id, &*self.entry, self.edition, &*self.thread.cwd);
        let sessions = &self.app.mcp.sessions;
        let session = match self.session(&headers) {
            _ if method == "initialize" => sessions.open(self.app, place, None, message["params"].clone()),
            Some(session) if self.goes_on(&session) => session,
            Some(session) if !session.id.is_empty() => return gone(),
            // Its agent is older than this core.
            _ => sessions.open(self.app, place, Some(named(&headers)), json!({})),
        };
        if id.is_null() || method.is_empty() {
            session.told(message);
            return Response::builder().status(StatusCode::ACCEPTED).body(whole("")).expect("it has no header");
        }
        let params = message["params"].take();
        let known = match self.servers.first() {
            _ if self.entry.is_empty() => search::known(&self.servers, &method, &params),
            None => None,
            Some(server) => session.known(server, &method, &params).map_err(Trouble::from).transpose(),
        };
        if let Some(known) = known {
            return under(&session, reply(StatusCode::OK, &told(&id, known)));
        }
        let (hears, stopped) = session.wait(&id);
        let (servers, asks) = (self.servers, session.clone());
        let work = async move {
            let answer = match servers.first() {
                _ if asks.entry.is_empty() => search::call(&asks, &servers, params).await,
                None => protected::answer(asks.app, asks.thread, &method, params).await,
                Some(server) => asks.ask(server, &method, params).await,
            };
            if answer.is_err() && method == "initialize" {
                asks.app.mcp.sessions.end(|session| std::ptr::eq(session, &*asks));
            }
            answer
        };
        stream(&session, Some(Work { id, work: work.boxed(), stopped }), hears)
    }
}

/// The name an agent gives its session.
fn named(headers: &HeaderMap) -> String {
    headers.get(SESSION).and_then(|name| name.to_str().ok()).unwrap_or_default().into()
}

/// An answer on its way.
struct Work {
    id: Value,
    work: BoxFuture<'static, Answer>,
    /// The agent said that it does not wait any more, or its session ended.
    stopped: oneshot::Receiver<()>,
}

/// What an agent hears next.
async fn next(
    session: &Session,
    work: &mut Option<Work>,
    hears: &mut UnboundedReceiver<Value>,
) -> Option<(String, bool)> {
    let is_waiting = work.is_some();
    let answered = async {
        let Some(Work { id, work, stopped }) = work else { return std::future::pending().await };
        tokio::select! {
            answer = work => Some(told(id, answer)),
            _ = stopped => session.is_over().then(|| told(id, Err(Trouble::cut()))),
        }
    };
    let mut answered = pin!(answered);
    tokio::select! {
        biased;
        heard = hears.recv() => match heard {
            Some(message) => Some((event(&message), true)),
            None if is_waiting => Some((event(&answered.as_mut().await?), false)),
            None => None,
        },
        answer = &mut answered => Some((event(&answer?), false)),
        () = sleep(LULL) => Some((": still there\n\n".into(), true)),
    }
}

/// Streams what comes for an agent, until the answer it waits for if it waits for one. Nothing is asked of a server any
/// more once the agent hangs up.
fn stream(session: &Arc<Session>, work: Option<Work>, hears: UnboundedReceiver<Value>) -> Response<Body> {
    let events = unfold(Some((session.clone(), work, hears)), async |state| {
        let (session, mut work, mut hears) = state?;
        let (said, more) = next(&session, &mut work, &mut hears).await?;
        Some((Ok(Frame::data(said.into())), more.then_some((session, work, hears))))
    });
    let mut response = Response::new(BodyExt::boxed_unsync(StreamBody::new(events)));
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("text/event-stream"));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    under(session, response)
}

fn told(id: &Value, answer: Answer) -> Value {
    match answer {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err(Trouble::Said(Fault { code, message, data })) => {
            let mut said = failure(id, code, &message);
            if !data.is_null() {
                said["error"]["data"] = data;
            }
            said
        }
        Err(trouble) => failure(id, code::INTERNAL.into(), &trouble.text()),
    }
}

/// An answer with the name of its session.
fn under(session: &Session, mut answer: Response<Body>) -> Response<Body> {
    if let Ok(name) = session.id.parse()
        && !session.id.is_empty()
    {
        answer.headers_mut().insert(SESSION, name);
    }
    answer
}

pub fn event(message: &Value) -> String {
    format!("event: message\ndata: {message}\n\n")
}

pub fn failure(id: &Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// What the door itself refuses.
pub fn fault(code: i32, message: &str) -> Trouble {
    Trouble::Said(Fault { code: code.into(), message: message.into(), data: Value::Null })
}

/// The version an agent asks for, if it is one that this door speaks.
pub fn version(params: &Value) -> &'static str {
    VERSIONS.into_iter().find(|version| params["protocolVersion"] == *version).unwrap_or(VERSIONS[0])
}
