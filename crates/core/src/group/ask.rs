//! How one machine asks another for something: [`ask`] on one side, [`hear`] on the other. What there is to ask for is one
//! [table](super::operations).
//!
//! A question is signed by the machine that asks and sealed for the one it goes to, so neither the way nor the address
//! has to be trusted. Between two that are only [linked](super::links) it is signed. It is done once at most: whoever
//! hears it twice, by two addresses or from somebody who listened, answers the first. One that is asked again because
//! its answer got lost is another question, so each of them has to bear that.

mod heard;

pub use super::operations::*;
pub use heard::{Said, answered, closed, hear, is_sealed, listen, named, sealed, whole_body};

use super::{bridge, keep, quota::Turn, roster, roster::Member, seal, visits};
use crate::{
    App,
    error::{Error, Result, log},
    keys, order, policy, token, web,
};
use anyhow::{Context, anyhow};
use api::{Time, policy::Rule};
use futures_util::{StreamExt, stream::FuturesUnordered};
use hyper::{Request, StatusCode, header::CONTENT_TYPE};
use seal::{Answer, Way};
use serde::{Deserialize, Serialize};
use serde_json::value::{RawValue, to_raw_value};
use std::time::Duration;
use tokio::time::{sleep, timeout};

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
/// What a question comes to that another machine turned away for its [quota](super::quota).
pub const TOO_MUCH: &str = "this machine asked too much this minute";
/// How long that is at most, in milliseconds.
const LONGEST: u64 = 61_000;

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
        let asked: Self = api::json::read(read(theirs, "", &text)?)?;
        if asked.goes(&way.from, &way.to) {
            Ok((asked, answer))
        } else {
            Err(anyhow!("it is for another machine").into())
        }
    }

    /// What the machine `from` only signed, for all to read.
    pub fn signed(app: &App, from: &str, theirs: &str, signature: &str, body: &[u8]) -> Result<Self> {
        let text = std::str::from_utf8(body)?;
        let asked: Self = api::json::read(text)?;
        let is_theirs = keys::vouched(theirs, text, signature) && asked.goes(from, &app.keys.id);
        if is_theirs { Ok(asked) } else { Err(anyhow!("somebody else says it").into()) }
    }

    fn goes(&self, from: &str, to: &str) -> bool {
        self.from == from && self.to == to && (1..=100).contains(&self.nonce.len())
    }

    pub fn body(&self) -> &str {
        self.payload.as_deref().map_or("null", RawValue::get)
    }

    /// Whether the clock of whoever asks is with this one.
    pub fn is_fresh(&self) -> bool {
        Time::now().0.abs_diff(self.at.0) <= APART.as_millis() as u64
    }

    /// Whether it is heard now, from one that may ask for `most` in a minute.
    pub fn turn(&self, app: &App, most: u32) -> Turn {
        // As long as it is fresh, and a second more: that was looked at a moment ago.
        let long = APART + Duration::from_secs(1);
        app.group.askers.lock().entry(self.from.clone()).or_default().hear(&self.nonce, self.at, long, most)
    }
}

impl Reply {
    /// The time here, for a question that is not [fresh](Asked::is_fresh).
    pub fn clock() -> Self {
        Self { error: Some(CLOCK.into()), now: Some(Time::now()), ..Self::default() }
    }

    /// For one that asked for too much in this minute.
    pub fn later(wait: Duration) -> Self {
        Self { error: Some("peer rate limit".into()), retry_ms: Some(wait.as_millis() as u64), ..Self::default() }
    }

    /// What the machine with the key `theirs` answers to the question that this nonce names.
    pub fn read(theirs: &str, text: &str, nonce: &str) -> anyhow::Result<Self> {
        Self::of(read(theirs, "", text)?, nonce)
    }

    /// The same of a text whose signature was looked at.
    pub fn of(text: &str, nonce: &str) -> anyhow::Result<Self> {
        let reply: Self = api::json::read(text)?;
        anyhow::ensure!(reply.nonce == nonce, "it answers another question");
        Ok(reply)
    }
}

/// Asks another machine, of the group or [linked](super::links). A refusal is its last word. With [`Error::Unavailable`] it may answer later.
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
    keys::check().map_err(|error| Error::Unavailable(error.problem().message))?;
    if !member.is_linked() {
        policy::check(Rule::NetworkGroups).map_err(|error| Error::Unavailable(error.problem().message))?;
    }
    let (id, name) = (&member.card.core_id, &member.card.name);
    let away = |error| Error::Unavailable(format!("{name} does not answer: {error:#}"));
    let payload = to_raw_value(body)?;
    for is_last in [false, true] {
        let payload = payload.clone();
        let said = if member.is_linked() {
            bridge::put(app, member, O::NAME, payload, limit).await
        } else {
            put(app, member, O::NAME, payload, limit).await
        };
        let (status, reply) = said.map_err(away)?;
        if status == StatusCode::TOO_MANY_REQUESTS && limit > LIMIT && !is_last {
            // Nothing was done, and what takes long can wait for the next minute.
            sleep(Duration::from_millis(reply.retry_ms.unwrap_or(LONGEST)).min(Duration::from_millis(LONGEST))).await;
            continue;
        }
        if let Some(now) = reply.now.filter(|_| status == StatusCode::CONFLICT) {
            app.group.peers.lock().entry(id.clone()).or_default().ahead = now.0 - Time::now().0;
            continue;
        }
        if reply.gone && !member.is_linked() {
            return Err(gone(app, member)?);
        }
        visits::heard(app, id)?;
        return match reply.error {
            None => Ok(serde_json::from_str(reply.result.as_deref().map_or("null", RawValue::get))?),
            Some(error) if status == StatusCode::BAD_REQUEST => Err(Error::Refused(error)),
            Some(_) if status == StatusCode::TOO_MANY_REQUESTS => {
                Err(Error::Unavailable(format!("{name}: {TOO_MUCH}")))
            }
            Some(error) => Err(Error::Unavailable(format!("{name}: {error}"))),
        };
    }
    Err(away(anyhow!("it took this for a question of another time")))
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

/// One question to every address of a machine, and the first answer that is its own. An app of the owner that
/// [carries](bridge) for it is asked last.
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
    let asked = Asked::new(app, to, ahead, operation, payload.clone());
    let sealed = asked.seal(app, &member.card.sealed).map_err(Error::into_anyhow)?;
    let ((body, answer), nonce) = (&sealed, &asked.nonce);
    let known = app.read(|view| roster(view)).map_err(Error::into_anyhow)?;
    let mut addresses = known.map_or_else(Vec::new, |roster| roster.addresses(to));
    order::by_key(&mut addresses, |address| Some(address) != last.as_ref());
    let tries = addresses.iter().map(|address| async move {
        let request = Request::post(format!("{address}{ROUTE}")).header(PEER, own).body(body.clone())?;
        let (status, text) = send(request, answer, limit).await?;
        let reply = Reply::read(&member.card.public_key, &text, nonce)?;
        anyhow::Ok((address, status, reply))
    });
    let first = first(tries.collect(), LATER).await.context("it has no address").flatten();
    let (address, status, reply) = match first {
        Ok(first) => first,
        Err(error) if app.group.carriers.reach(to) => {
            let carried = bridge::carry(app, member, operation, payload, limit).await;
            app.group.peers.lock().entry(to.clone()).or_default().carried = carried.is_ok();
            return carried.map_err(|carried| anyhow!("{error:#}; through the owner app: {carried:#}"));
        }
        Err(error) => return Err(error),
    };
    let mut peers = app.group.peers.lock();
    let peer = peers.entry(to.clone()).or_default();
    (peer.address, peer.carried) = (Some(address.clone()), false);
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

/// What `text` says, if the machine with this key signed it.
pub fn read<'a>(theirs: &str, kind: &str, text: &'a str) -> anyhow::Result<&'a str> {
    seal::read(theirs, kind, text).map_err(Error::into_anyhow)
}

#[cfg(test)]
mod tests {
    use super::*;

    type Said = Result<&'static str, &'static str>;

    /// An address, which may never answer.
    async fn address(says: Option<Said>) -> Said {
        match says {
            Some(said) => said,
            None => std::future::pending().await,
        }
    }

    #[tokio::test]
    async fn an_address_that_never_answers_holds_nobody_up() {
        let ask = async |says: Vec<Option<Said>>| {
            first(says.into_iter().map(address).collect(), Duration::from_millis(1)).await
        };
        assert_eq!(ask(vec![None, Some(Err("no")), Some(Ok("yes"))]).await, Some(Ok("yes")));
        assert_eq!(ask(vec![Some(Err("no")), Some(Err("never"))]).await, Some(Err("never")));
        assert_eq!(ask(vec![]).await, None);
    }
}
