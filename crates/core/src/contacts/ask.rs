//! How a contact is asked for something, and answered: as between the [machines of a group](crate::group::ask), over
//! the [link](super::link) that it or this machine keeps open. Whoever calls may ask at the address of the other too,
//! for a link can fall while an answer is on its way.

use super::{Known, OFF, call, find, is_on, link, operations, taken, through};
use crate::{
    App,
    error::{Error, Result, log},
    group::{
        ask::{Asked, LARGEST, LARGEST_ANSWER, Operation, PEER, ROUTE, Reply, answered, closed, named, whole_body},
        seal::{Answer, SEALED, SIGNATURE},
    },
    policy,
    server::{Body, reply},
    web,
};
use anyhow::{bail, ensure};
use api::{Time, policy::Rule};
use hyper::{Request, Response, StatusCode, body::Incoming, header::CONTENT_TYPE};
use serde_json::{
    json,
    value::{RawValue, to_raw_value},
};
use std::time::Duration;
use tokio::time::Instant;

/// How long a contact has to answer.
pub const LIMIT: Duration = Duration::from_secs(5);
/// How many times one may ask in a minute.
const OFTEN: u32 = 120;
const MINUTE: Duration = Duration::from_secs(60);
/// The same as [`OFF`] in the words of the first cores that had contacts: they know them by heart, and wait then.
const OFF_THERE: &str = "contacts are off on this machine (Settings, General, What agents may do alone); ask the owner to turn them on with: boite settings request contacts true --why \"<reason>\"";
/// Clocks this close are the same: that is how long a question may travel.
const SAME: i64 = 5000;

/// An answer as it came, or as it goes.
pub struct Said {
    pub status: StatusCode,
    pub body: Vec<u8>,
    pub is_sealed: bool,
}

/// How often a contact asked lately.
pub struct Often {
    since: Instant,
    times: u32,
}

impl Default for Often {
    fn default() -> Self {
        Self { since: Instant::now(), times: 0 }
    }
}

impl Often {
    /// How long it has to wait, if it asked too often.
    fn wait(&mut self) -> Option<Duration> {
        if self.since.elapsed() > MINUTE {
            *self = Self::default();
        }
        (self.times >= OFTEN).then(|| MINUTE.saturating_sub(self.since.elapsed()) + Duration::from_millis(1))
    }
}

/// Asks a contact. A refusal is its last word. With [`Error::Unavailable`] it may answer later.
pub async fn ask<O: Operation>(app: &'static App, known: &Known, body: &O::Body) -> Result<O::Answer> {
    let payload = to_raw_value(body)?;
    let said = match &known.through {
        Some(through) => through::ask(app, known, through, O::NAME, payload).await?,
        None => ask_raw(app, known, O::NAME, payload).await?,
    };
    Ok(serde_json::from_str(said.get())?)
}

/// The same of one that this machine is linked to, for what nobody here reads.
pub async fn ask_raw(
    app: &'static App,
    known: &Known,
    operation: &str,
    payload: Box<RawValue>,
) -> Result<Box<RawValue>> {
    let (id, name) = (&known.core_id, &known.name);
    let away = |error| Error::Unavailable(format!("{name} does not answer: {error:#}"));
    for _ in 0..2 {
        let asked = Asked::new(app, id, ahead(app, id), operation, payload.clone());
        let (body, answer) = asked.seal(app, &known.sealed)?;
        let (status, reply) = carry(app, known, &body, &answer, &asked.nonce).await.map_err(away)?;
        if let Some(now) = reply.now.filter(|_| status == StatusCode::CONFLICT) {
            learn(app, id, now);
            continue;
        }
        return match reply.error {
            None => reply.result.map_or_else(|| Ok(to_raw_value(&())?), Ok),
            Some(error) if status == StatusCode::BAD_REQUEST && !is_off_there(&error) => Err(Error::Refused(error)),
            Some(error) => Err(Error::Unavailable(format!("{name}: {error}"))),
        };
    }
    Err(away(anyhow::anyhow!("its clock does not stand still")))
}

/// Whether contacts are off at the other side, by its owner or their administrator. What waits for it goes on waiting.
pub fn is_off_there(error: &str) -> bool {
    let ruled = |key: &str| error.contains(&format!(": blocked by your organization's policy, key network.{key} in "));
    error.starts_with(OFF_THERE) || error.starts_with(OFF) || ruled("contacts") || ruled("lan")
}

async fn carry(
    app: &'static App,
    known: &Known,
    body: &[u8],
    answer: &Answer,
    nonce: &str,
) -> anyhow::Result<(StatusCode, Reply)> {
    let open = |said: Said| {
        ensure!(said.is_sealed, "{}", said.status);
        let text = answer.open(&said.body).map_err(Error::into_anyhow)?;
        Ok((said.status, Reply::read(&known.public_key, &text, nonce)?))
    };
    let said = link::carry(app, &known.core_id, body).await;
    let by_link = said.map(open);
    let Some(url) = &known.url else {
        return by_link.unwrap_or_else(|| bail!("it is not linked right now, and calls again by itself"));
    };
    if let Some(Ok(answered)) = by_link {
        return Ok(answered);
    }
    let at = call::place(app, known).await?;
    let request = Request::post(format!("{url}{ROUTE}"))
        .header(CONTENT_TYPE, "application/json")
        .header(PEER, &app.keys.id)
        .header(SIGNATURE, SEALED)
        .body(body.to_vec())?;
    let (head, body) = web::whole(web::dial(request, at), LIMIT, LARGEST_ANSWER).await?.into_parts();
    let is_sealed = named(&head.headers, SIGNATURE) == SEALED;
    open(Said { status: head.status, body: body.into(), is_sealed })
}

/// How far the clock of a contact is ahead of this one, in milliseconds.
pub fn ahead(app: &App, id: &str) -> i64 {
    app.contacts.peers.lock().get(id).map_or(0, |peer| peer.ahead)
}

/// A contact says what time it is there. Whether that is news.
pub fn learn(app: &App, id: &str, now: Time) -> bool {
    let ahead = now.0 - Time::now().0;
    let mut peers = app.contacts.peers.lock();
    let before = &mut peers.entry(id.into()).or_default().ahead;
    let is_news = (ahead - *before).abs() >= SAME;
    if is_news {
        *before = if ahead.abs() < SAME { 0 } else { ahead };
    }
    is_news
}

/// A question of a contact that proved who it is.
pub struct Heard {
    from: Known,
    asked: Asked,
    answer: Answer,
}

/// A contact asks something at the address of this machine. One that proves nothing is told nothing.
pub async fn hear(app: &'static App, request: Request<Incoming>) -> Result<Heard, Response<Body>> {
    let (head, body) = request.into_parts();
    let Some(body) = whole_body(body, LARGEST).await else {
        return Err(reply(StatusCode::FORBIDDEN, &json!({ "error": "invalid signed message" })));
    };
    let is_sealed = named(&head.headers, SIGNATURE) == SEALED;
    listen(app, named(&head.headers, PEER), is_sealed, &body).map_err(Said::reply)
}

/// The same of what came by its link.
pub async fn answer(app: &'static App, from: &str, is_sealed: bool, body: &[u8]) -> Said {
    match listen(app, from, is_sealed, body) {
        Ok(heard) => heard.answer(app).await,
        Err(refusal) => refusal,
    }
}

fn listen(app: &'static App, from: &str, is_sealed: bool, body: &[u8]) -> Result<Heard, Said> {
    let plain = |status, why: &str| Said { status, body: json!({ "error": why }).to_string().into(), is_sealed: false };
    let Ok(Some(known)) = app.read(|view| find(view, from)) else {
        return Err(plain(StatusCode::FORBIDDEN, "unknown peer"));
    };
    if !is_sealed {
        return Err(plain(StatusCode::BAD_REQUEST, "contacts exchange sealed requests only"));
    }
    let Ok((asked, answer)) = Asked::open(app, from, &known.public_key, body) else {
        return Err(plain(StatusCode::FORBIDDEN, "invalid signed message"));
    };
    let heard = Heard { from: known, asked, answer };
    if !heard.asked.is_fresh() {
        return Err(heard.say(app, StatusCode::CONFLICT, Reply::clock()));
    }
    let wait = app.contacts.peers.lock().entry(from.into()).or_default().often.wait();
    if let Some(wait) = wait {
        let (error, retry_ms) = (Some("peer rate limit".into()), Some(wait.as_millis() as u64));
        return Err(heard.say(app, StatusCode::TOO_MANY_REQUESTS, Reply { error, retry_ms, ..Reply::default() }));
    }
    // Before it is counted: whoever repeats what a contact said does not speak for it.
    if !heard.asked.is_first(app) {
        return Err(plain(StatusCode::FORBIDDEN, "invalid signed message"));
    }
    app.contacts.peers.lock().entry(from.into()).or_default().often.times += 1;
    Ok(heard)
}

impl Said {
    pub fn reply(self) -> Response<Body> {
        match self.is_sealed {
            true => answered(self.status, self.body),
            false => reply(self.status, &serde_json::from_slice(&self.body).unwrap_or(json!({}))),
        }
    }
}

impl Heard {
    fn say(&self, app: &App, status: StatusCode, reply: Reply) -> Said {
        let reply = Reply { nonce: self.asked.nonce.clone(), ..reply };
        Said { status, body: closed(app, "", &reply, &self.answer), is_sealed: true }
    }

    pub async fn answer(self, app: &'static App) -> Said {
        let refuse = |status, error| self.say(app, status, Reply { error: Some(error), ..Reply::default() });
        if let Some(why) = why_off(app) {
            return refuse(StatusCode::BAD_REQUEST, why);
        }
        let operation = &self.asked.operation;
        match taken::waits(app, &self.from, operation, self.asked.body()) {
            Ok(false) => {}
            Ok(true) => return refuse(StatusCode::SERVICE_UNAVAILABLE, taken::HELD.into()),
            Err(error) => log!("contacts: what {} says does not wait: {error:?}", self.from.core_id),
        }
        let answered = operations::run(app, self.from.clone(), operation, self.asked.body()).await;
        // It may have taken a while, and the owner turned contacts off meanwhile.
        if let Some(why) = why_off(app) {
            return refuse(StatusCode::BAD_REQUEST, why);
        }
        match answered {
            Ok(result) => self.say(app, StatusCode::OK, Reply { result: Some(result), ..Reply::default() }),
            Err(Error::Internal(error)) => {
                log!("contacts: {operation} of {}: {error:?}", self.from.core_id);
                refuse(StatusCode::INTERNAL_SERVER_ERROR, "Machine could not process the request".into())
            }
            Err(error @ Error::Unavailable(_)) => refuse(StatusCode::SERVICE_UNAVAILABLE, error.problem().message),
            Err(error) => refuse(StatusCode::BAD_REQUEST, error.problem().message),
        }
    }
}

/// Why this machine does nothing for its contacts right now, in the words that every version waits at.
pub fn why_off(app: &'static App) -> Option<String> {
    if let Err(error) = policy::check(Rule::NetworkContacts) {
        let file = error.problem().data.and_then(|data| Some(data["file"].as_str()?.to_string())).unwrap_or_default();
        return Some(format!("contacts: blocked by your organization's policy, key network.contacts in {file}"));
    }
    let is_on = app.read(|view| Ok(is_on(view))).unwrap_or_default();
    (!is_on).then(|| OFF_THERE.into())
}

/// Whether what somebody signed is of now and was never said before. One whose clock is off hears the time here.
pub fn fresh(app: &App, from: &str, nonce: &str, at: Time) -> Result<()> {
    if nonce.is_empty() || nonce.len() > 100 {
        return Err(Error::Invalid("nonce: expected 1 to 100 characters".into()));
    }
    let now = Time::now();
    if now.0.abs_diff(at.0) > MINUTE.as_millis() as u64 {
        return Err(Error::Because("at: expected the current time, within a minute".into(), json!({ "clock": now })));
    }
    if !app.door.lock().is_new(format!("contact {from} {nonce}"), at + MINUTE) {
        return Err(Error::Refused("nonce: already used; this request was replayed".into()));
    }
    Ok(())
}
