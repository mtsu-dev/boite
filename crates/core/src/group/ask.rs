//! How one machine asks another for something: [`ask`] on one side, [`hear`] on the other. What there is to ask for is one
//! [table](super::operations).
//!
//! A question is signed by the machine that asks and sealed for the one it goes to, so neither the way nor the address
//! has to be trusted. It is done once at most: whoever hears it twice, by two addresses or from somebody who listened,
//! answers the first. One that is asked again because its answer got lost is another question, so each of them has to
//! bear that.

pub use super::operations::*;

use super::{keep, roster, roster::Member, seal, visits};
use crate::{
    App,
    error::{Error, Result, log},
    policy,
    server::{Body, reply, whole},
    token, web,
};
use anyhow::{Context, anyhow};
use api::{Time, policy::Rule};
use bytes::Bytes;
use futures_util::{StreamExt, stream::FuturesUnordered};
use http_body_util::{BodyExt, Limited};
use hyper::{
    Request, Response, StatusCode,
    body::Incoming,
    header::{CACHE_CONTROL, CONTENT_TYPE, HeaderMap, ORIGIN},
};
use seal::{Answer, Way};
use serde::{Deserialize, Serialize};
use serde_json::{
    json,
    value::{RawValue, to_raw_value},
};
use std::time::Duration;
use tokio::time::timeout;

pub const ROUTE: &str = "/agent-messages";
/// The header that says who asks.
pub const PEER: &str = "x-boite-peer";
/// How much a question and an answer may weigh.
pub const LARGEST: usize = 256 << 10;
pub const LARGEST_ANSWER: usize = 4 << 20;
/// How long an address has to answer, and how long before the next one is tried beside it.
pub const LIMIT: Duration = Duration::from_secs(8);
/// What a question comes to that another machine did not hear, for this one is out.
pub const OUT: &str = "This machine was removed from its group.";
const LATER: Duration = Duration::from_secs(1);
/// How far the clocks of two machines may be apart. One that is further is told the time, and says that one.
const APART: Duration = Duration::from_secs(60);
const CLOCK: &str = "clock";
const GONE: &str = "this machine was removed from the group";

#[derive(Serialize, Deserialize)]
pub struct Asked {
    from: String,
    to: String,
    pub at: Time,
    pub nonce: String,
    pub operation: String,
    #[serde(default, skip_serializing_if = "api::none")]
    payload: Option<Box<RawValue>>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reply {
    pub nonce: String,
    #[serde(default, skip_serializing_if = "api::none")]
    pub result: Option<Box<RawValue>>,
    #[serde(default, skip_serializing_if = "api::none")]
    pub error: Option<String>,
    /// Whoever asked is out of the group.
    #[serde(default, skip_serializing_if = "api::is_false")]
    pub gone: bool,
    /// The time there, for one whose clock is off.
    #[serde(default, skip_serializing_if = "api::none")]
    pub now: Option<Time>,
    /// How long to wait before asking again, for one that asks too much.
    #[serde(default, skip_serializing_if = "api::none")]
    pub retry_ms: Option<u64>,
}

impl Asked {
    /// A question for the machine `to`, whose clock is `ahead` of this one.
    pub fn new(app: &App, to: &str, ahead: i64, operation: &str, payload: Box<RawValue>) -> Self {
        Self {
            from: app.keys.id.clone(),
            to: to.into(),
            at: Time(Time::now().0 + ahead),
            nonce: token::new(),
            operation: operation.into(),
            payload: Some(payload),
        }
    }

    /// For the key of the machine it goes to. Gives what opens the answer too.
    pub fn seal(&self, app: &App, theirs: &str) -> Result<(Vec<u8>, Answer)> {
        let text = seal::sign(&app.keys, "", &serde_json::to_string(self)?);
        seal::seal(&text, theirs, Way { from: self.from.clone(), to: self.to.clone() }, None)
    }

    /// What the machine `from` sealed for this one, and signed with the key `theirs`.
    pub fn open(app: &App, from: &str, theirs: &str, body: &[u8]) -> Result<(Self, Answer)> {
        let way = Way { from: from.into(), to: app.keys.id.clone() };
        let (text, answer) = seal::open(body, &app.keys, way.clone(), None)?;
        let asked: Self = serde_json::from_str(read(theirs, "", &text)?)?;
        let is_ours = asked.from == way.from && asked.to == way.to && asked.nonce.len() <= 100;
        if is_ours { Ok((asked, answer)) } else { Err(anyhow!("it is for another machine").into()) }
    }

    pub fn body(&self) -> &str {
        self.payload.as_deref().map_or("null", RawValue::get)
    }

    /// Whether the clock of whoever asks is with this one.
    pub fn is_fresh(&self) -> bool {
        Time::now().0.abs_diff(self.at.0) <= APART.as_millis() as u64
    }

    /// Whether nobody said this before.
    pub fn is_first(&self, app: &App) -> bool {
        app.door.lock().is_new(format!("asked {} {}", self.from, self.nonce), self.at + APART)
    }
}

impl Reply {
    /// The time here, for a question that is not [fresh](Asked::is_fresh).
    pub fn clock() -> Self {
        Self { error: Some(CLOCK.into()), now: Some(Time::now()), ..Self::default() }
    }

    /// What the machine with the key `theirs` answers to the question that this nonce names.
    pub fn read(theirs: &str, text: &str, nonce: &str) -> anyhow::Result<Self> {
        let reply: Self = serde_json::from_str(read(theirs, "", text)?)?;
        anyhow::ensure!(reply.nonce == nonce, "it answers another question");
        Ok(reply)
    }
}

/// Asks another machine of the group. A refusal is its last word. With [`Error::Unavailable`] it may answer later.
pub async fn ask<O: Operation>(app: &'static App, member: &Member, body: &O::Body) -> Result<O::Answer> {
    ask_within::<O>(app, member, body, LIMIT).await
}

/// The same of something that takes longer.
pub async fn ask_within<O: Operation>(
    app: &'static App,
    member: &Member,
    body: &O::Body,
    limit: Duration,
) -> Result<O::Answer> {
    policy::check(Rule::NetworkGroups).map_err(|error| Error::Unavailable(error.problem().message))?;
    let (id, name) = (&member.card.core_id, &member.card.name);
    let away = |error| Error::Unavailable(format!("{name} does not answer: {error:#}"));
    let payload = to_raw_value(body)?;
    for _ in 0..2 {
        let (status, reply) = put(app, member, O::NAME, payload.clone(), limit).await.map_err(away)?;
        if let Some(now) = reply.now.filter(|_| status == StatusCode::CONFLICT) {
            app.group.peers.lock().entry(id.clone()).or_default().ahead = now.0 - Time::now().0;
            continue;
        }
        if reply.gone {
            return Err(gone(app, member)?);
        }
        visits::heard(app, id)?;
        return match reply.error {
            None => Ok(serde_json::from_str(reply.result.as_deref().map_or("null", RawValue::get))?),
            Some(error) if status == StatusCode::BAD_REQUEST => Err(Error::Refused(error)),
            Some(error) => Err(Error::Unavailable(format!("{name}: {error}"))),
        };
    }
    Err(away(anyhow!("its clock does not stand still")))
}

/// A machine that is still in says that this one is out.
fn gone(app: &'static App, by: &Member) -> Result<Error> {
    app.write(|tx| {
        if roster(tx)?.is_some_and(|roster| roster.member(&by.card.core_id).is_some_and(|now| now.epoch == by.epoch)) {
            log!("group: {} says that this machine was removed", by.card.name);
            keep(tx, None)?;
        }
        Ok(())
    })?;
    Ok(Error::Refused(OUT.into()))
}

/// One question to every address of a machine, and the first answer that is its own.
async fn put(
    app: &'static App,
    member: &Member,
    operation: &str,
    payload: Box<RawValue>,
    limit: Duration,
) -> anyhow::Result<(StatusCode, Reply)> {
    let (own, to) = (&app.keys.id, &member.card.core_id);
    let (last, ahead) = {
        let peers = app.group.peers.lock();
        peers.get(to).map_or((None, 0), |peer| (peer.address.clone(), peer.ahead))
    };
    let asked = Asked::new(app, to, ahead, operation, payload);
    let sealed = asked.seal(app, &member.card.sealed).map_err(Error::into_anyhow)?;
    let ((body, answer), nonce) = (&sealed, &asked.nonce);
    let known = app.read(|view| roster(view)).map_err(Error::into_anyhow)?;
    let mut addresses = known.map_or_else(Vec::new, |roster| roster.addresses(to));
    addresses.sort_by_key(|address| Some(address) != last.as_ref());
    let tries = addresses.iter().map(|address| async move {
        let request = Request::post(format!("{address}{ROUTE}")).header(PEER, own).body(body.clone())?;
        let (status, text) = send(request, answer, limit).await?;
        let reply = Reply::read(&member.card.public_key, &text, nonce)?;
        anyhow::Ok((address, status, reply))
    });
    let first = first(tries.collect(), LATER).await.context("it has no address")?;
    let (address, status, reply) = first?;
    app.group.peers.lock().entry(to.clone()).or_default().address = Some(address.clone());
    Ok((status, reply))
}

/// What a machine answers to something sealed, opened.
pub async fn send(
    mut request: Request<Vec<u8>>,
    answer: &Answer,
    limit: Duration,
) -> anyhow::Result<(StatusCode, String)> {
    let headers = request.headers_mut();
    headers.insert(CONTENT_TYPE, "application/json".parse()?);
    headers.insert(seal::SIGNATURE, seal::SEALED.parse()?);
    let (head, body) = web::member(request, limit, LARGEST_ANSWER).await?.into_parts();
    let is_sealed = head.headers.get(seal::SIGNATURE).is_some_and(|how| how == seal::SEALED);
    anyhow::ensure!(is_sealed, "{}", head.status);
    Ok((head.status, answer.open(&body).map_err(Error::into_anyhow)?))
}

/// Tries one after the other, the next when one failed or has not ended `later`, and keeps the first that succeeds.
/// Gives the last error if none does.
pub async fn first<T, E>(tries: Vec<impl Future<Output = Result<T, E>>>, later: Duration) -> Option<Result<T, E>> {
    let (mut waiting, mut running, mut failed) = (tries.into_iter(), FuturesUnordered::new(), None);
    loop {
        let next = waiting.next();
        let ended = if next.is_some() {
            running.extend(next);
            timeout(later, running.next()).await.ok().flatten()
        } else if running.is_empty() {
            return failed;
        } else {
            running.next().await
        };
        match ended {
            Some(Ok(done)) => return Some(Ok(done)),
            Some(Err(error)) => failed = Some(Err(error)),
            None => {}
        }
    }
}

/// A question of a machine that proved who it is.
pub struct Heard {
    from: Member,
    asked: Asked,
    answer: Answer,
}

/// Reads a question. Whoever sent it is told nothing more than that until they proved who they are.
pub async fn hear(app: &'static App, request: Request<Incoming>) -> Result<Heard, Response<Body>> {
    let refused = |why| reply(StatusCode::FORBIDDEN, &json!({ "error": why }));
    let (head, body) = request.into_parts();
    let from = named(&head.headers, PEER);
    let known = app.read(|view| Ok(roster(view)?.and_then(|roster| roster.cores.get(from).cloned())));
    let Some(from) = known.ok().flatten().filter(|_| is_sealed(&head.headers)) else {
        return Err(refused("unknown peer"));
    };
    let Some(body) = whole_body(body, LARGEST).await else { return Err(refused("invalid signed message")) };
    let opened = Asked::open(app, &from.card.core_id, &from.card.public_key, &body);
    let Ok((asked, answer)) = opened else { return Err(refused("invalid signed message")) };
    let heard = Heard { from, asked, answer };
    if !heard.asked.is_fresh() {
        return Err(heard.sealed(app, StatusCode::CONFLICT, Reply::clock()));
    }
    if !heard.asked.is_first(app) {
        return Err(refused("invalid signed message"));
    }
    if heard.from.removed {
        let reply = Reply { error: Some(GONE.into()), gone: true, ..Reply::default() };
        return Err(heard.sealed(app, StatusCode::GONE, reply));
    }
    Ok(heard)
}

impl Heard {
    pub async fn answer(self, app: &'static App) -> Response<Body> {
        let done = match visits::heard(app, &self.from.card.core_id) {
            Ok(()) => run(app, self.from.clone(), &self.asked.operation, self.asked.body()).await,
            Err(error) => Err(error),
        };
        let (status, error) = match done {
            Ok(result) => return self.sealed(app, StatusCode::OK, Reply { result: Some(result), ..Reply::default() }),
            Err(Error::Internal(error)) => {
                log!("group: {} of {}: {error:?}", self.asked.operation, self.from.card.name);
                (StatusCode::INTERNAL_SERVER_ERROR, "Machine could not process the request".into())
            }
            Err(error @ Error::Unavailable(_)) => (StatusCode::SERVICE_UNAVAILABLE, error.problem().message),
            Err(error) => (StatusCode::BAD_REQUEST, error.problem().message),
        };
        self.sealed(app, status, Reply { error: Some(error), ..Reply::default() })
    }

    fn sealed(&self, app: &App, status: StatusCode, reply: Reply) -> Response<Body> {
        let reply = Reply { nonce: self.asked.nonce.clone(), ..reply };
        sealed(app, status, "", &reply, &self.answer)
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

/// What `text` says, if the machine with this key signed it.
pub fn read<'a>(theirs: &str, kind: &str, text: &'a str) -> anyhow::Result<&'a str> {
    seal::read(theirs, kind, text).map_err(Error::into_anyhow)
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
