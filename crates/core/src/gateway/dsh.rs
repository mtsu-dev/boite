//! The one model of DeepSeek Harness, which the core asks in its place: no key ever reaches that agent.
//!
//! Its process sends its requests to an address of this core that holds its own token. They go on to one route of
//! Douane, with nothing in them but what a model reads, and each answer has to say that the plan of the owner paid for
//! it. After one that does not, the agent is gone.

use super::{Address, Way};
use crate::{
    App, attachments,
    error::{Error, Result, log, refuse},
    providers::Provider,
    server::{Body, whole},
    store::Db,
    token, turns, web,
};
use agents::{Protocol, TOKEN, dsh::ROUTE};
use api::{ThreadId, threads::Thread};
use bytes::Bytes;
use futures_util::stream::unfold;
use http_body_util::{BodyExt, Limited, StreamBody};
use hyper::{
    Request, Response, StatusCode,
    body::{Frame, Incoming},
    header::{AUTHORIZATION, CONTENT_TYPE, HeaderValue},
};
use serde::{Deserialize, Serialize};
use serde_json::{
    Value, json,
    value::{RawValue, to_raw_value},
};
use std::{collections::BTreeMap, io, mem::take, time::Duration};

/// Where an agent asks, before its token.
pub const DOOR: &str = "/dsh/";
const PAGE: &str = "/v1/chat/completions";
/// Its requests hold the images of a turn.
const LARGEST: usize = 128 << 20;
/// How long the answer to one question may take. Whoever asks has less patience than that.
const LIMIT: Duration = Duration::from_secs(600);
const UNPAID: &str = "Douane did not confirm OpenCode Go billing";
const OFF: &str = "dsh requires an enabled Douane subscription proxy with OpenCode Go";
/// What a model reads. The rest could choose another route, or another way to pay.
const FIELDS: [&str; 17] = [
    "model",
    "messages",
    "tools",
    "tool_choice",
    "tool_stream",
    "parallel_tool_calls",
    "stream",
    "stream_options",
    "max_tokens",
    "max_completion_tokens",
    "temperature",
    "top_p",
    "stop",
    "store",
    "thinking",
    "reasoning_effort",
    "response_format",
];

/// The address a process of dsh is given, up to the page it asks.
pub fn door(app: &App) -> String {
    format!("{}{DOOR}{TOKEN}/v1", app.url)
}

/// The gateway it goes through, or in a sentence why it has none.
pub fn gateway(db: &Db, provider: &Provider) -> Result<Address> {
    match super::of(db, provider)? {
        Some(gateway) if gateway.way == Way::Dsh => Ok(gateway.to),
        _ => refuse!("{OFF}"),
    }
}

/// Makes sure that the gateway has the model, before anybody picks it.
pub async fn check(app: &'static App, provider: &Provider) -> Result<()> {
    let Some(gateway) = app.read(|view| super::of(view, provider))? else {
        refuse!("{} runs only through Douane; turn it on in Settings to list its model", provider.name);
    };
    let listed = gateway.get("models", "list its models").await?.unwrap_or_default();
    if !rows(&listed["data"]).any(|model| model["id"] == ROUTE) {
        let (gateway, agent) = (gateway.name(), &provider.name);
        return Err(Error::Unavailable(format!("{gateway} does not serve {ROUTE}, the only model {agent} runs on")));
    }
    Ok(())
}

fn rows(listed: &Value) -> impl Iterator<Item = &Value> {
    listed.as_array().into_iter().flatten()
}

/// Answers a process of dsh, if its token is that of one.
pub async fn answer(
    app: &'static App,
    request: Request<Incoming>,
    holder: impl FnOnce(&str) -> Option<ThreadId>,
) -> Response<Body> {
    let asked = request.uri().path()[DOOR.len()..].strip_suffix(PAGE).map(token::hash);
    let known = asked.and_then(|token| holder(&token)).and_then(|thread| {
        let address = app.read(|view| {
            let provider = app.providers.get(&view.get::<Thread>(thread)?.provider_id)?;
            if provider.protocol == Some(Protocol::Dsh) { gateway(view, &provider).map(Some) } else { Ok(None) }
        });
        Some((thread, address.ok()??))
    });
    let Some((thread, gateway)) = known else { return says(StatusCode::NOT_FOUND, "") };
    let body = Limited::new(request.into_body(), LARGEST).collect().await.map(|body| body.to_bytes());
    let Some(asked) = body.ok().and_then(|body| Asked::read(&body)) else {
        return says(StatusCode::BAD_REQUEST, "Expected the OpenCode Go DeepSeek model");
    };
    let (streams, session) = (asked.streams(), format!("dsh-{thread}"));
    let Ok(answer) = gateway.request(&session, &asked).map(web::open) else {
        return says(StatusCode::BAD_GATEWAY, "The Douane request failed");
    };
    let Ok(answer) = answer.await else {
        return says(StatusCode::BAD_GATEWAY, "The Douane request failed");
    };
    let status = answer.status();
    if !status.is_success() {
        return says(status, &format!("Douane refused the OpenCode Go request ({})", status.as_u16()));
    }
    if streams {
        return passed(app, thread, answer);
    }
    let Ok(answer) = Limited::new(answer.into_body(), LARGEST).collect().await.map(|body| body.to_bytes()) else {
        return says(StatusCode::BAD_GATEWAY, "The Douane request failed");
    };
    if !is_paid(&serde_json::from_slice(&answer).unwrap_or_default()) {
        expel(app, thread);
        return says(StatusCode::FORBIDDEN, UNPAID);
    }
    log!(Info, "dsh: billing_source=go");
    typed(StatusCode::OK, whole(answer), HeaderValue::from_static("application/json"))
}

/// One question and its answer, with no process and no conversation.
pub async fn ask(app: &'static App, provider: &Provider, asked: crate::ask::Question) -> Result<String> {
    let gateway = app.read(|view| gateway(view, provider))?;
    let mut prompt = asked.prompt;
    attachments::load(&mut prompt.attachments, None)?;
    let (text, images) = prompt.split();
    let image =
        |(kind, data)| json!({ "type": "image_url", "image_url": { "url": format!("data:{kind};base64,{data}") } });
    let content: Vec<Value> = images.into_iter().map(image).chain([json!({ "type": "text", "text": text })]).collect();
    let effort = asked.effort.unwrap_or_else(|| "max".into());
    let mut body = json!({ "model": ROUTE, "messages": [{ "role": "user", "content": content }], "stream": false });
    body["thinking"] = json!({ "type": if effort == "off" { "disabled" } else { "enabled" } });
    if effort != "off" {
        body["reasoning_effort"] = json!(effort);
    }
    let request = gateway.request(&format!("dsh-one-shot-{}", agents::uuid('4')), &body)?;
    let answer = web::whole(web::open(request), LIMIT.min(asked.limit), LARGEST).await;
    let Ok(answer) = answer else { refuse!("dsh: Douane returned 502") };
    if !answer.status().is_success() {
        refuse!("dsh: Douane returned {}", answer.status().as_u16());
    }
    let answer: Value = serde_json::from_slice(answer.body()).unwrap_or_default();
    if !is_paid(&answer) {
        refuse!("dsh: {UNPAID}");
    }
    match answer["choices"][0]["message"]["content"].as_str().map(str::trim) {
        Some(text) if !text.is_empty() => Ok(text.into()),
        _ => refuse!("dsh returned no answer"),
    }
}

impl Address {
    fn request(&self, session: &str, body: &impl Serialize) -> Result<Request<Vec<u8>>> {
        Ok(Request::post(format!("{}/chat/completions", self.api))
            .header(CONTENT_TYPE, "application/json")
            .header("x-opencode-session", session)
            .header(AUTHORIZATION, format!("Bearer {}", self.key()))
            .body(serde_json::to_vec(body)?)?)
    }
}

/// What dsh asks the model, each field as it wrote it.
#[derive(Serialize)]
struct Asked(BTreeMap<String, Box<RawValue>>);

impl Asked {
    /// `None` for anything but a request to the one model.
    fn read(body: &[u8]) -> Option<Self> {
        let mut fields: BTreeMap<String, Box<RawValue>> = serde_json::from_slice(body).ok()?;
        fields.retain(|name, _| FIELDS.contains(&&**name));
        let model: String = serde_json::from_str(fields.get("model")?.get()).ok()?;
        let messages = fields.get_mut("messages")?;
        let mut said: Vec<Message> = serde_json::from_str(messages.get()).ok()?;
        if current_images(&mut said) {
            *messages = to_raw_value(&said).ok()?;
        }
        (model == ROUTE).then_some(Self(fields))
    }

    fn streams(&self) -> bool {
        self.0.get("stream").is_some_and(|streams| streams.get() == "true")
    }
}

/// A message, of which Boite reads what it is made of and who says it.
#[derive(Serialize, Deserialize)]
struct Message {
    #[serde(default, skip_serializing_if = "Value::is_null")]
    role: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    content: Option<Value>,
    #[serde(flatten)]
    rest: BTreeMap<String, Value>,
}

/// The plan takes no image that the model already answered. Those it has not seen yet stay, all of them, and whether
/// any went is told.
fn current_images(messages: &mut [Message]) -> bool {
    let omitted = json!({ "type": "text",
        "text": "[Earlier image omitted. Use read_image to inspect the file again.]" });
    let seen = messages.iter().rposition(|message| message.role == "assistant").unwrap_or_default();
    let blocks = messages[..seen].iter_mut().filter_map(|message| message.content.as_mut()?.as_array_mut()).flatten();
    let mut images = blocks.filter(|block| block["type"] == "image_url").peekable();
    let changes = images.peek().is_some();
    images.for_each(|image| *image = omitted.clone());
    changes
}

/// Whether the plan paid for an answer.
fn is_paid(answer: &Value) -> bool {
    source(answer).is_some_and(|source| source == "go")
}

fn source(answer: &Value) -> Option<&Value> {
    let usage = &answer["usage"];
    let told = if usage["opencode"].is_object() { &usage["opencode"] } else { usage };
    told.get("billing_source")
}

/// An answer that comes in pieces: who paid is said near its end.
#[derive(Default)]
struct Bill {
    line: Vec<u8>,
    is_paid: bool,
}

impl Bill {
    /// Whether nothing speaks against passing these bytes on.
    fn read(&mut self, bytes: &[u8]) -> bool {
        for byte in bytes {
            if *byte != b'\n' {
                self.line.push(*byte);
            } else if !self.is_fine() {
                return false;
            }
        }
        true
    }

    fn is_fine(&mut self) -> bool {
        let line = take(&mut self.line);
        let Some(told) = line.strip_prefix(b"data:").map(<[u8]>::trim_ascii) else { return true };
        if told == b"[DONE]" {
            return self.is_paid;
        }
        let told: Value = serde_json::from_slice(told).unwrap_or_default();
        let Some(source) = source(&told) else { return true };
        self.is_paid = source == "go";
        self.is_paid
    }

    /// The same, once all of it was read.
    fn ends(&mut self) -> bool {
        self.is_fine() && self.is_paid
    }
}

/// Passes an answer on as it comes, up to where it turns out that somebody else pays.
fn passed(app: &'static App, thread: ThreadId, answer: Response<Incoming>) -> Response<Body> {
    let kind = answer.headers().get(CONTENT_TYPE).cloned();
    let body = Some((answer.into_body(), Bill::default()));
    let pieces = unfold(body, move |state| async move {
        let (mut body, mut bill) = state?;
        let refused = || {
            expel(app, thread);
            Some((Err(io::Error::other(UNPAID)), None))
        };
        match body.frame().await {
            Some(Ok(piece)) => {
                let piece = piece.into_data().unwrap_or_default();
                if bill.read(&piece) { Some((Ok(Frame::data(piece)), Some((body, bill)))) } else { refused() }
            }
            Some(Err(error)) => Some((Err(io::Error::other(error)), None)),
            None if bill.ends() => {
                log!(Info, "dsh: billing_source=go");
                None
            }
            None => refused(),
        }
    });
    let kind = kind.unwrap_or(HeaderValue::from_static("text/event-stream"));
    typed(StatusCode::OK, StreamBody::new(pieces).boxed_unsync(), kind)
}

/// Nobody goes on spending what the owner did not mean to spend.
fn expel(app: &'static App, thread: ThreadId) {
    log!("dsh: billing_source=other");
    if let Err(error) = turns::expel(app, thread, &format!("dsh: {UNPAID}")) {
        log!("{thread}: {error:?}");
    }
}

fn says(status: StatusCode, words: &str) -> Response<Body> {
    typed(status, whole(Bytes::copy_from_slice(words.as_bytes())), HeaderValue::from_static("text/plain;charset=utf-8"))
}

fn typed(status: StatusCode, body: Body, kind: HeaderValue) -> Response<Body> {
    let mut response = Response::new(body);
    *response.status_mut() = status;
    response.headers_mut().insert(CONTENT_TYPE, kind);
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bill(pieces: &[&str]) -> bool {
        let mut bill = Bill::default();
        pieces.iter().all(|piece| bill.read(piece.as_bytes())) && bill.ends()
    }

    #[test]
    fn an_answer_says_that_the_plan_paid_or_is_refused() {
        let go = r#"data: {"usage":{"opencode":{"billing_source":"go"}}}"#;
        assert!(bill(&[go, "\n\n", "data: [DONE]\n\n"]) && bill(&[&go[..30], &go[30..]]));
        assert!(bill(&["data: {\"usage\":{\"billing_source\":\"go\"}}\n"]));
        // Nobody said, or somebody else pays, whatever came before.
        assert!(!bill(&["data: {\"choices\":[]}\n\n", "data: [DONE]\n\n"]) && !bill(&["data: {\"choices\":[]}\n"]));
        assert!(!bill(&[go, "\n", "data: {\"usage\":{\"billing_source\":\"zen\"}}\n", go, "\n"]));
    }

    #[test]
    fn only_the_images_that_the_model_has_not_seen_go_with_a_request() {
        let image = |url: &str| json!({ "type": "image_url", "image_url": { "url": url } });
        let messages = json!([{ "role": "user", "content": [image("old")] }, { "role": "assistant", "content": "ok" },
            { "role": "tool", "tool_call_id": "1", "content": [image("left"), image("right")] }]);
        let asked = json!({ "model": ROUTE, "messages": messages, "stream": true, "provider": "other", "user": "u" });
        let asked = Asked::read(asked.to_string().as_bytes()).unwrap();
        assert!(asked.streams());
        let told = json!(asked);
        assert_eq!((told["provider"].is_null(), told["user"].is_null()), (true, true));
        assert_eq!(told["messages"][0]["content"][0]["type"], "text");
        assert_eq!(told["messages"][2], messages[2]);
        for other in [json!({ "model": "deepseek-official", "messages": [] }), json!({ "model": ROUTE }), json!([])] {
            assert!(Asked::read(other.to_string().as_bytes()).is_none(), "{other}");
        }
    }
}
