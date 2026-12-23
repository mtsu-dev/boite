//! Where the agents of this machine reach their servers. It keeps no session: what an agent may ask is read from the
//! journal each time, and what is known of a server is answered without it.

use super::{
    link::{Answer, Heard, Trouble, VERSIONS},
    links, of, search,
};
use crate::{
    App, protected,
    server::{Body, reply, whole},
};
use agents::rpc::Fault;
use api::{ThreadId, code, mcp::Server, threads::Thread};
use futures_util::{FutureExt, future::BoxFuture, stream::unfold};
use http_body_util::{BodyExt, Limited, StreamBody};
use hyper::{
    Method, Request, Response, StatusCode,
    body::{Frame, Incoming},
    header::{CACHE_CONTROL, CONTENT_TYPE, HeaderValue},
};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{
    sync::{
        mpsc::{UnboundedReceiver, unbounded_channel},
        oneshot,
    },
    time::sleep,
};

pub const ROUTE: &str = "/mcp";
/// The largest question.
const LARGEST: usize = 16 << 20;
/// How long a client hears nothing before it is told that somebody is still there. Some give up after five minutes.
const LULL: Duration = Duration::from_secs(60);

/// What an agent waits for: its conversation, the entry it asked, and the name it gave the request.
pub type Call = (ThreadId, String, String);

pub fn is_here(path: &str) -> bool {
    path.strip_prefix(ROUTE).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Answers a request of the agent of a conversation.
pub async fn answer(app: &'static App, thread: ThreadId, request: Request<Incoming>) -> Response<Body> {
    // It would hear here what a server has to say while nobody asks it anything.
    if request.method() != Method::POST {
        return reply(StatusCode::METHOD_NOT_ALLOWED, &json!({ "error": "This server speaks when it is asked." }));
    }
    let entry = request.uri().path()[ROUTE.len()..].trim_matches('/').to_string();
    let mut message = match message(request, LARGEST).await {
        Ok(message) => message,
        Err((status, code, why)) => return refused(status, code, why),
    };
    let (id, params) = (message["id"].take(), message["params"].take());
    let call = |id: &Value| (thread, entry.clone(), id.to_string());
    let method = message["method"].as_str().unwrap_or_default().to_string();
    if id.is_null() || method.is_empty() {
        if method == "notifications/cancelled" {
            // With two of that number nobody can tell whose it is, and both go on.
            let (call, mut calls) = (call(&params["requestId"]), app.mcp.calls.lock());
            if calls.get(&call).is_some_and(|same| same.len() == 1) {
                calls.remove(&call);
            }
        }
        return Response::builder().status(StatusCode::ACCEPTED).body(whole("")).expect("it has no header");
    }
    let (goes_on, stopped) = oneshot::channel();
    let call = call(&id);
    app.mcp.calls.lock().entry(call.clone()).or_default().push(goes_on);
    let (heard, hears) = unbounded_channel();
    let work = ask(app, thread, entry, method, params, heard).boxed();
    talk(Talk { id, work, hears, stopped, _done: Done(app, call) })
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

/// An answer on its way.
struct Talk {
    id: Value,
    work: BoxFuture<'static, Answer>,
    hears: UnboundedReceiver<Value>,
    /// The agent said that it does not wait any more.
    stopped: oneshot::Receiver<()>,
    _done: Done,
}

struct Done(&'static App, Call);

impl Drop for Done {
    fn drop(&mut self) {
        let mut calls = self.0.mcp.calls.lock();
        if let Some(same) = calls.get_mut(&self.1) {
            same.retain(|call| !call.is_closed());
            if same.is_empty() {
                calls.remove(&self.1);
            }
        }
    }
}

/// Streams what a server says on its way to an answer, then the answer. Nothing is asked of it any more once the agent
/// hangs up.
fn talk(talk: Talk) -> Response<Body> {
    let events = unfold(Some(talk), async |talk| {
        let mut talk = talk?;
        let (said, more) = tokio::select! {
            biased;
            Some(notice) = talk.hears.recv() => (event(&notice), true),
            answer = &mut talk.work => (event(&match answer {
                Ok(result) => json!({ "jsonrpc": "2.0", "id": talk.id, "result": result }),
                Err(Trouble::Said(Fault { code, message, data })) => {
                    let mut said = failure(&talk.id, code, &message);
                    if !data.is_null() {
                        said["error"]["data"] = data;
                    }
                    said
                }
                Err(trouble) => failure(&talk.id, -32000, trouble.text()),
            }), false),
            _ = &mut talk.stopped => return None,
            () = sleep(LULL) => (": still there\n\n".into(), true),
        };
        Some((Ok(Frame::data(said.into())), more.then_some(talk)))
    });
    let mut response = Response::new(BodyExt::boxed_unsync(StreamBody::new(events)));
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("text/event-stream"));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn event(message: &Value) -> String {
    format!("event: message\ndata: {message}\n\n")
}

pub fn failure(id: &Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

async fn ask(
    app: &'static App,
    thread: ThreadId,
    entry: String,
    method: String,
    params: Value,
    heard: Heard,
) -> Answer {
    if protected::is_here(&entry) {
        return protected::answer(app, thread, &method, params).await;
    }
    let (Thread { cwd, .. }, servers) = app.read(|view| {
        let thread = view.get::<Thread>(thread)?;
        Ok((thread.clone(), of(app, view, &thread)?))
    })?;
    if entry.is_empty() {
        return search::answer(app, (thread, &servers, &cwd), &method, params, heard).await;
    }
    match servers.into_iter().find(|server| server.id == entry) {
        Some(server) => pass(app, &server, &cwd, &method, params, heard).await,
        None => Err(fault(-32000, &format!("The MCP server {entry} is turned off, or not for this conversation."))),
    }
}

/// What the door itself refuses.
pub fn fault(code: i32, message: &str) -> Trouble {
    Trouble::Said(Fault { code: code.into(), message: message.into(), data: Value::Null })
}

/// Has a server answer, unless what is known of it is enough.
async fn pass(app: &'static App, server: &Server, folder: &str, method: &str, params: Value, heard: Heard) -> Answer {
    if let Some(field) = links::field(method) {
        return Ok(json!({ field: links::list(app, server, folder, method).await? }));
    }
    match method {
        "initialize" => {
            let mut about = links::about(app, server, folder).await?;
            // What a server offers besides is for a single client: a level of its log, the news of a resource.
            let offers = ["tools", "prompts", "resources", "completions"];
            let offered = offers.into_iter().filter(|what| about["capabilities"][what].is_object());
            let offered = offered.map(|what| (what.to_string(), json!({}))).collect::<serde_json::Map<_, _>>();
            about["capabilities"] = offered.into();
            about["protocolVersion"] = json!(version(&params));
            Ok(about)
        }
        "ping" => Ok(json!({})),
        "tools/call" | "prompts/get" | "resources/read" | "completion/complete" => {
            links::ask(app, server, folder, method, params, heard).await
        }
        _ => Err(fault(code::UNKNOWN_METHOD, &format!("There is no {method}."))),
    }
}

/// The version an agent asks for, if it is one that this door speaks.
pub fn version(params: &Value) -> &'static str {
    VERSIONS.into_iter().find(|version| params["protocolVersion"] == *version).unwrap_or(VERSIONS[0])
}
