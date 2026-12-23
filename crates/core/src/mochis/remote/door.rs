//! Where an outside agent comes in with its token: a server of MCP with three tools.

use super::{live, notices::stamp, talk};
use crate::{
    App,
    error::{Result, log, refuse},
    mcp::{
        door::{failure, message, refused, version},
        link::VERSIONS,
    },
    server::{Body, bearer, reply, whole},
    token, update,
};
use api::{
    RemoteId, Time, code,
    remote::{Outcome, Went},
};
use hyper::{
    Method, Request, Response, StatusCode,
    body::Incoming,
    header::{ALLOW, HeaderName, HeaderValue, RETRY_AFTER, WWW_AUTHENTICATE},
};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::{collections::HashMap, time::Duration};
use tokio::time::Instant;

pub const ROUTE: &str = "/mcp/mochi/";
const LARGEST: usize = 256 << 10;
const MINUTE: Duration = Duration::from_secs(60);
const CALLS_A_MINUTE: u32 = 60;

const INSTRUCTIONS: &str = "This server reaches one mochi, an assistant on its owner's Boite. Requests are asynchronous: send_to_mochi starts a turn, or queues it while the mochi is busy, and answers at once with a request id. Read the reply with read_mochi_replies, after the last cursor you read; mochi_status shows the mochi's state and your last requests. When the owner set up a notify URL, Boite posts a notice there once a reply or a note from the mochi is ready; the notice carries no text, so read it with read_mochi_replies.";

/// How often each was called in the minute that runs.
pub type Calls = Mutex<HashMap<RemoteId, (Instant, u32)>>;

pub async fn answer(app: &'static App, request: Request<Incoming>) -> Response<Body> {
    enter(app, request).await.unwrap_or_else(|error| {
        log!("remote access: {error:?}");
        turned_away(StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong. Try again.")
    })
}

fn turned_away(status: StatusCode, why: &str) -> Response<Body> {
    reply(status, &json!({ "error": why }))
}

/// The same, with a header that says what to do about it.
fn turned_back(status: StatusCode, why: &str, name: HeaderName, value: HeaderValue) -> Response<Body> {
    let mut answer = turned_away(status, why);
    answer.headers_mut().insert(name, value);
    answer
}

/// Lets in who has the token of an access that is on, and not too often.
async fn enter(app: &'static App, request: Request<Incoming>) -> Result<Response<Body>> {
    let nobody = || Ok(turned_away(StatusCode::NOT_FOUND, "There is nothing here."));
    let Ok(id) = request.uri().path()[ROUTE.len()..].parse::<RemoteId>() else { return nobody() };
    if app.read(|view| live(view, id))?.is_none() {
        return nobody();
    }
    if request.method() != Method::POST {
        let (why, post) = ("This server speaks when it is asked.", HeaderValue::from_static("POST"));
        return Ok(turned_back(StatusCode::METHOD_NOT_ALLOWED, why, ALLOW, post));
    }
    let token = bearer(request.headers()).map(token::hash);
    let is_in = || token.as_ref() == Some(&app.mcp.safe.remote(id).token);
    let stranger = || {
        let (why, how) = ("This needs the token of the access.", HeaderValue::from_static("Bearer realm=\"boite\""));
        Ok(turned_back(StatusCode::UNAUTHORIZED, why, WWW_AUTHENTICATE, how))
    };
    let at = Time::now();
    let called = |outcome, status| {
        let now = Outcome { at, outcome, status };
        app.write(|tx| stamp(tx, id, |access| &mut access.last_call, now)).map(drop)
    };
    if !is_in() {
        called(Went::Refused, Some(401))?;
        return stranger();
    }
    if let Some(wait) = is_too_often(app, id) {
        called(Went::Refused, Some(429))?;
        let wait = HeaderValue::from(wait.as_secs().max(1));
        return Ok(turned_back(StatusCode::TOO_MANY_REQUESTS, "This is too often.", RETRY_AFTER, wait));
    }
    let spoken = request.headers().get("mcp-protocol-version");
    if spoken.is_some_and(|spoken| VERSIONS.iter().all(|version| spoken != version)) {
        let why = format!("Expected one of these in MCP-Protocol-Version: {}", VERSIONS.join(", "));
        return Ok(refused(StatusCode::BAD_REQUEST, code::INVALID_REQUEST, &why));
    }
    let message = message(request, LARGEST).await;
    // The body took its time, and the person may have closed the door meanwhile.
    if !is_in() {
        return stranger();
    }
    let message = match message {
        Ok(message) if message["jsonrpc"] == "2.0" => message,
        Ok(_) => {
            return Ok(refused(StatusCode::BAD_REQUEST, code::INVALID_REQUEST, "Expected one JSON-RPC 2.0 message."));
        }
        Err((status, code, why)) => return Ok(refused(status, code, why)),
    };
    called(Went::Ok, None)?;
    hear(app, id, &message)
}

/// How long until one that called too often is heard again.
fn is_too_often(app: &App, id: RemoteId) -> Option<Duration> {
    let mut calls = app.remote_calls.lock();
    let (since, times) = calls.entry(id).or_insert_with(|| (Instant::now(), 0));
    if since.elapsed() >= MINUTE {
        (*since, *times) = (Instant::now(), 0);
    }
    *times += 1;
    (*times > CALLS_A_MINUTE).then(|| MINUTE.saturating_sub(since.elapsed()))
}

fn hear(app: &'static App, access: RemoteId, message: &Value) -> Result<Response<Body>> {
    let wrong = |why| Ok(refused(StatusCode::BAD_REQUEST, code::INVALID_REQUEST, why));
    if message.get("id").is_some_and(|id| !(id.is_string() || id.is_number())) {
        return wrong("Expected a string or a number as the id.");
    }
    if message.get("method").is_some_and(|method| !method.is_string()) {
        return wrong("Expected a string as the method.");
    }
    let (Some(id), Some(method)) = (message.get("id"), message["method"].as_str()) else {
        return Ok(Response::builder().status(StatusCode::ACCEPTED).body(whole(""))?);
    };
    let params = &message["params"];
    let result = match method {
        "initialize" => Ok(json!({ "protocolVersion": version(params),
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": { "name": "boite", "version": *update::VERSION }, "instructions": INSTRUCTIONS })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => call(app, access, params["name"].as_str().unwrap_or_default(), &params["arguments"]),
        _ => Err((code::UNKNOWN_METHOD, format!("There is no {method}."))),
    };
    let said = match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, why)) => failure(id, code.into(), &why),
    };
    Ok(reply(StatusCode::OK, &said))
}

/// What a tool answers, or the code and the words of what is wrong with the call.
fn call(app: &'static App, id: RemoteId, tool: &str, given: &Value) -> Result<Value, (i32, String)> {
    let run = match tool {
        "mochi_status" => talk::status,
        "send_to_mochi" => talk::send,
        "read_mochi_replies" => talk::read,
        _ => return Err((code::INVALID_PARAMS, "There is no such tool.".into())),
    };
    let done = app.write(|tx| {
        let Some((access, mochi)) = live(tx, id)? else { refuse!("The mochi is gone.") };
        run(tx, &access, &mochi, given)
    });
    Ok(match done {
        Ok(done) => json!({ "content": [{ "type": "text", "text": done.to_string() }], "structuredContent": done }),
        Err(error) => json!({ "content": [{ "type": "text", "text": error.problem().message }], "isError": true }),
    })
}

fn tools() -> Value {
    json!([
        {
            "name": "mochi_status",
            "title": "Mochi status",
            "description": "The mochi's name and state (idle, working, paused, over-budget or archived) and the state of your last 10 requests.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "send_to_mochi",
            "title": "Send to the mochi",
            "description": "Sends a message to the mochi, which answers in a turn of its own. Answers at once: started, queued while it is busy, busy when a request already waits (try again later), or refused. Read the reply with read_mochi_replies. Send the same request_id again to retry safely: the mochi is never woken twice for it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "message": { "type": "string", "minLength": 1, "maxLength": talk::LONGEST_MESSAGE,
                        "description": "What to tell or ask the mochi." },
                    "request_id": { "type": "string", "minLength": 1, "maxLength": 64, "pattern": "^[A-Za-z0-9_-]+$",
                        "description": "Your id for this request, letters, digits, underscores or hyphens; one is made when left out." },
                },
                "required": ["message"],
                "additionalProperties": false,
            },
        },
        {
            "name": "read_mochi_replies",
            "title": "Read the mochi's replies",
            "description": "The mochi's replies to your requests and the notices it sent you, oldest first, after a cursor. Never the rest of its conversation. A reply in state working is a turn still running; its final reply comes as a later item.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "after": { "type": "string", "pattern": "^[0-9]{1,15}$",
                        "description": "The cursor of the last item you read; left out, the oldest kept." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 20, "default": 5,
                        "description": "How many items, 1 to 20." },
                },
                "additionalProperties": false,
            },
            "annotations": { "readOnlyHint": true },
        },
    ])
}
