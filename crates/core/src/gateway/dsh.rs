//! The model of DeepSeek Harness, which the core asks in its place: no key ever reaches that agent.
//!
//! Its process sends its requests to an address of this core that holds its own token. They go on to a [source](sources)
//! of Douane, the one that the conversation is on, with nothing in them but what a model reads. An answer of OpenCode Go
//! has to say that the plan of the owner paid for it. After one that does not, the agent is gone.

mod asked;
mod bill;
mod known;
pub mod sources;

pub use known::{Known, forget};

use super::{Address, Way};
use crate::{
    App, attachments,
    error::{Result, log, refuse},
    providers::Provider,
    server::{Body, whole},
    store::{Db, View},
    token,
    turns::{self, Run},
};
use agents::{Protocol, TOKEN};
use api::{ThreadId, threads::Thread};
use asked::Asked;
use bill::{Bill, is_paid};
use bytes::Bytes;
use futures_util::stream::unfold;
use http_body_util::{BodyExt, Limited, StreamBody};
use hyper::{
    Request, Response, StatusCode,
    body::{Frame, Incoming},
    header::{AUTHORIZATION, CONTENT_TYPE, HeaderValue},
};
use known::FAILED;
use serde_json::{Value, json};
use sources::AUTO;
use std::{io, time::Duration};
use tokio::time::timeout;

/// Where an agent asks, before its token.
pub const DOOR: &str = "/dsh/";
const PAGE: &str = "/v1/chat/completions";
/// Its requests hold the images of a turn.
const LARGEST: usize = 128 << 20;
/// How long the answer to one question may take. Whoever asks has less patience than that.
const LIMIT: Duration = Duration::from_secs(600);
const UNPAID: &str = "Douane did not confirm OpenCode Go billing";
const OFF: &str = "dsh requires an enabled Douane subscription proxy with a DeepSeek model";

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

/// Where the requests of a conversation go, and for which model. What a process was started with counts: the person may
/// have chosen another one for the next turn already.
fn serving(app: &App, db: &View, thread: ThreadId) -> Result<Option<(Address, String)>> {
    let about = db.get::<Thread>(thread)?;
    let provider = app.providers.get(&about.provider_id)?;
    if provider.protocol != Some(Protocol::Dsh) {
        return Ok(None);
    }
    let run = db.find::<Run>(thread)?;
    let model = run.and_then(|run| run.session.asked_model().map(String::from));
    Ok(Some((gateway(db, &provider)?, model.unwrap_or_else(|| AUTO.into()))))
}

/// Answers a process of dsh, if its token is that of one.
pub async fn answer(
    app: &'static App,
    request: Request<Incoming>,
    holder: impl FnOnce(&str) -> Option<ThreadId>,
) -> Response<Body> {
    let asked = request.uri().path()[DOOR.len()..].strip_suffix(PAGE).map(token::hash);
    let known = asked
        .and_then(|token| holder(&token))
        .and_then(|thread| Some((thread, app.read(|view| serving(app, view, thread)).ok()??)));
    let Some((thread, (gateway, model))) = known else { return says(StatusCode::NOT_FOUND, "") };
    let body = Limited::new(request.into_body(), LARGEST).collect().await.map(|body| body.to_bytes());
    let Some(asked) = body.ok().and_then(|body| Asked::read(&body)) else {
        return says(StatusCode::BAD_REQUEST, "Expected the DeepSeek model of this relay");
    };
    let (route, answer) = match app.sources.send(&gateway, Some(thread), &model, &asked).await {
        Ok(answer) => answer,
        Err((status, words)) => return says(status, &words),
    };
    // The others have one way to pay alone, and say nothing of it.
    let is_go = is_go(&route);
    let unpaid = move || {
        app.sources.unpaid(&gateway, &route);
        expel(app, thread);
    };
    if asked.streams() || !is_go {
        return passed(answer, is_go.then_some(unpaid));
    }
    let Some(answer) = read(answer).await else { return says(StatusCode::BAD_GATEWAY, FAILED) };
    if !is_paid(&serde_json::from_slice(&answer).unwrap_or_default()) {
        unpaid();
        return says(StatusCode::FORBIDDEN, UNPAID);
    }
    log!(Info, "dsh: billing_source=go");
    typed(StatusCode::OK, whole(answer), HeaderValue::from_static("application/json"))
}

fn is_go(route: &str) -> bool {
    sources::plan(route) == "opencode_go"
}

async fn read(answer: Response<Incoming>) -> Option<Bytes> {
    Some(Limited::new(answer.into_body(), LARGEST).collect().await.ok()?.to_bytes())
}

/// One question and its answer, with no process and no conversation.
pub async fn ask(app: &'static App, provider: &Provider, asked: crate::ask::Question) -> Result<String> {
    let gateway = app.read(|view| gateway(view, provider))?;
    let mut prompt = asked.prompt;
    attachments::load(&mut prompt, None)?;
    let (text, images) = prompt.split();
    let image =
        |(kind, data)| json!({ "type": "image_url", "image_url": { "url": format!("data:{kind};base64,{data}") } });
    let content: Vec<Value> = images.into_iter().map(image).chain([json!({ "type": "text", "text": text })]).collect();
    let question = Asked::once(&content, asked.effort.as_deref())?;
    let model = asked.model.filter(|model| !matches!(&**model, "" | "default")).unwrap_or_else(|| AUTO.into());
    let answer = async {
        let (route, answer) = app.sources.send(&gateway, None, &model, &question).await.map_err(|(_, words)| words)?;
        let answer: Value = serde_json::from_slice(&read(answer).await.ok_or(FAILED)?).unwrap_or_default();
        if is_go(&route) && !is_paid(&answer) {
            app.sources.unpaid(&gateway, &route);
            return Err(UNPAID.to_string());
        }
        Ok(answer)
    };
    let answer = timeout(LIMIT.min(asked.limit), answer).await.unwrap_or_else(|_| Err(FAILED.into()));
    let answer = match answer {
        Ok(answer) => answer,
        Err(why) => refuse!("dsh: {why}"),
    };
    match answer["choices"][0]["message"]["content"].as_str().map(str::trim) {
        Some(text) if !text.is_empty() => Ok(text.into()),
        _ => refuse!("dsh returned no answer"),
    }
}

impl Address {
    fn request(&self, session: &str, body: Vec<u8>) -> Result<Request<Vec<u8>>> {
        Ok(Request::post(format!("{}/chat/completions", self.api))
            .header(CONTENT_TYPE, "application/json")
            .header("x-opencode-session", session)
            .header(AUTHORIZATION, format!("Bearer {}", self.key()))
            .body(body)?)
    }
}

/// Passes an answer on as it comes. One that has to say who paid goes as far as where it turns out that somebody else
/// does, and `unpaid` is then told.
fn passed(answer: Response<Incoming>, unpaid: Option<impl FnOnce() + Send + 'static>) -> Response<Body> {
    let kind = answer.headers().get(CONTENT_TYPE).cloned();
    let body = Some((answer.into_body(), unpaid.map(|unpaid| (Bill::default(), unpaid))));
    let pieces = unfold(body, move |state| async move {
        let (mut body, mut bill) = state?;
        match body.frame().await {
            Some(Ok(piece)) => {
                let piece = piece.into_data().unwrap_or_default();
                if bill.as_mut().is_none_or(|(bill, _)| bill.read(&piece)) {
                    return Some((Ok(Frame::data(piece)), Some((body, bill))));
                }
            }
            Some(Err(error)) => return Some((Err(io::Error::other(error)), None)),
            None if bill.as_mut().is_none_or(|(bill, _)| bill.ends()) => {
                if bill.is_some() {
                    log!(Info, "dsh: billing_source=go");
                }
                return None;
            }
            None => {}
        }
        if let Some((_, unpaid)) = bill {
            unpaid();
        }
        Some((Err(io::Error::other(UNPAID)), None))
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
