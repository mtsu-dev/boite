//! The end of a machine that is asked: who asks is looked at first, and then what for.

use super::{Asked, LARGEST, LIMIT, PEER, Reply, run};
use crate::{
    App,
    error::{Error, Result, log},
    group::{
        links, roster,
        roster::Member,
        seal::{self, Answer},
        visits,
    },
    policy,
    server::{Body, whole},
};
use api::policy::Rule;
use bytes::Bytes;
use http_body_util::{BodyExt, Limited};
use hyper::{
    Request, Response, StatusCode,
    body::Incoming,
    header::{CACHE_CONTROL, CONTENT_TYPE, HeaderMap, ORIGIN},
};
use serde::Serialize;
use tokio::time::timeout;

/// How often a machine may ask in a minute, and what one that asks more is told.
const MOST: u32 = 120;
const TOO_MUCH: &str = "peer rate limit";
const GONE: &str = "this machine was removed from the group";

/// An answer as it goes back.
pub struct Said {
    pub status: StatusCode,
    pub body: Vec<u8>,
    pub signature: String,
}

impl Said {
    /// To whoever proved nothing.
    fn refused(why: &str) -> Self {
        Self { status: StatusCode::FORBIDDEN, body: why.into(), signature: String::new() }
    }

    pub fn reply(self) -> Response<Body> {
        let kind = if self.signature.is_empty() { "text/plain; charset=utf-8" } else { "application/json" };
        let response = Response::builder()
            .status(self.status)
            .header(CONTENT_TYPE, kind)
            .header(CACHE_CONTROL, "no-store")
            .header(seal::SIGNATURE, self.signature);
        response.body(whole(self.body)).expect("the headers are texts")
    }
}

/// A question of a machine that proved who it is.
pub struct Heard {
    from: Member,
    asked: Asked,
    /// What seals the answer, for one that asked sealed.
    answer: Option<Answer>,
}

/// Reads a question. Whoever sent it is told nothing more than that until they proved who they are.
pub async fn hear(app: &'static App, request: Request<Incoming>) -> Result<Heard, Response<Body>> {
    let refused = |why| Said::refused(why).reply();
    let (head, body) = request.into_parts();
    let (from, signature) = (named(&head.headers, PEER), named(&head.headers, seal::SIGNATURE));
    // It is no page.
    if head.headers.contains_key(ORIGIN) || known(app, from, signature == seal::SEALED).is_none() {
        return Err(refused("unknown peer"));
    }
    let Some(body) = whole_body(body, LARGEST).await else { return Err(refused("invalid signed message")) };
    listen(app, from, signature, &body).map_err(Said::reply)
}

/// Whoever speaks for a machine, as what it may be heard: as one of the group, even if it was sent away, or as one that
/// is [linked](super::super::links).
fn known(app: &'static App, id: &str, is_sealed: bool) -> Option<Member> {
    let known = app.read(|view| {
        let member = roster(view)?.and_then(|roster| roster.cores.get(id).cloned());
        let link = links::find(view, id)?.map(Member::linked);
        Ok(match (member, link) {
            (Some(member), Some(link)) => Some(if is_sealed && !member.removed { member } else { link }),
            (member, link) => member.or(link),
        })
    });
    known.ok().flatten().filter(|known| known.is_linked() || !policy::forbids(Rule::NetworkGroups))
}

/// The same of what somebody else [brought](super::super::bridge).
pub fn listen(app: &'static App, from: &str, signature: &str, body: &[u8]) -> Result<Heard, Said> {
    let is_sealed = signature == seal::SEALED;
    let Some(from) = known(app, from, is_sealed) else { return Err(Said::refused("unknown peer")) };
    let (id, key) = (&from.card.core_id, &from.card.public_key);
    let opened = if is_sealed {
        Asked::open(app, id, key, body).map(|(asked, answer)| (asked, Some(answer)))
    } else {
        Asked::signed(app, id, key, signature, body).map(|asked| (asked, None))
    };
    let Ok((asked, answer)) = opened else { return Err(Said::refused("invalid signed message")) };
    let heard = Heard { from, asked, answer };
    let refuse =
        |status, error: &str| Err(heard.say(app, status, Reply { error: Some(error.into()), ..Reply::default() }));
    if !heard.asked.is_fresh() {
        return Err(heard.say(app, StatusCode::CONFLICT, Reply::clock()));
    }
    if !heard.asked.is_first(app) {
        return Err(Said::refused("invalid signed message"));
    }
    let wait = app.group.peers.lock().entry(heard.from.card.core_id.clone()).or_default().asked.spend(MOST);
    if let Some(wait) = wait {
        visits::heard(app, &heard.from.card.core_id).unwrap_or_else(|error| log!("group: {error:?}"));
        let retry_ms = Some(wait.as_millis() as u64);
        let reply = Reply { error: Some(TOO_MUCH.into()), retry_ms, ..Reply::default() };
        return Err(heard.say(app, StatusCode::TOO_MANY_REQUESTS, reply));
    }
    if heard.from.removed {
        let reply = Reply { error: Some(GONE.into()), gone: true, ..Reply::default() };
        return Err(heard.say(app, StatusCode::GONE, reply));
    }
    if !is_sealed && !heard.from.is_linked() {
        return refuse(StatusCode::BAD_REQUEST, "machines of a group exchange sealed requests only");
    }
    Ok(heard)
}

impl Heard {
    pub async fn answer(self, app: &'static App) -> Said {
        let operation = &self.asked.operation;
        let allowed = if self.from.is_linked() { links::check_operation(operation) } else { Ok(()) };
        let done = match allowed.and_then(|()| visits::heard(app, &self.from.card.core_id)) {
            Ok(()) => run(app, self.from.clone(), operation, self.asked.body()).await,
            Err(error) => Err(error),
        };
        let (status, error) = match done {
            Ok(result) => return self.say(app, StatusCode::OK, Reply { result: Some(result), ..Reply::default() }),
            Err(Error::Internal(error)) => {
                log!("group: {operation} of {}: {error:?}", self.from.card.name);
                (StatusCode::INTERNAL_SERVER_ERROR, "Machine could not process the request".into())
            }
            Err(error @ Error::Unavailable(_)) => (StatusCode::SERVICE_UNAVAILABLE, error.problem().message),
            Err(error) => (StatusCode::BAD_REQUEST, error.problem().message),
        };
        self.say(app, status, Reply { error: Some(error), ..Reply::default() })
    }

    fn say(&self, app: &App, status: StatusCode, reply: Reply) -> Said {
        let reply = Reply { nonce: self.asked.nonce.clone(), ..reply };
        if let Some(answer) = &self.answer {
            return Said { status, body: closed(app, "", &reply, answer), signature: seal::SEALED.into() };
        }
        let body = serde_json::to_string(&reply).expect("an answer serialises");
        Said { status, signature: app.keys.sign(&body), body: body.into() }
    }
}

/// Something only the machine that asked can read.
pub fn closed(app: &App, kind: &str, reply: &impl Serialize, answer: &Answer) -> Vec<u8> {
    let body = serde_json::to_string(reply).expect("an answer serialises");
    answer.seal(&seal::sign(&app.keys, kind, &body)).expect("a text of any length can be sealed")
}

pub fn sealed(app: &App, status: StatusCode, kind: &str, reply: &impl Serialize, answer: &Answer) -> Response<Body> {
    answered(status, closed(app, kind, reply, answer))
}

/// The answer that carries what was [closed].
pub fn answered(status: StatusCode, body: Vec<u8>) -> Response<Body> {
    let response = Response::builder()
        .status(status)
        .header(CONTENT_TYPE, "application/json")
        .header(CACHE_CONTROL, "no-store")
        .header(seal::SIGNATURE, seal::SEALED);
    response.body(whole(body)).expect("the headers are texts")
}

pub fn named<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    headers.get(name).and_then(|value| value.to_str().ok()).unwrap_or_default()
}

/// A machine speaks sealed, and it is no page.
pub fn is_sealed(headers: &HeaderMap) -> bool {
    named(headers, seal::SIGNATURE) == seal::SEALED && !headers.contains_key(ORIGIN)
}

pub async fn whole_body(body: Incoming, largest: usize) -> Option<Bytes> {
    let body = timeout(LIMIT, Limited::new(body, largest).collect()).await.ok()?.ok()?;
    Some(body.to_bytes())
}
