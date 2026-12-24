//! Where a service outside sends what happened: one address a trigger, that its secret opens. The service either sends
//! the secret, or signs what it sends with it.
//!
//! Whoever has only a signature is a stranger until all of the body is read. So few of them are read at once, from one
//! place and for one trigger, and those who sent the secret itself never wait for them.

use super::{waiting::Held, waiting::caught};
use crate::{
    App,
    error::{Result, log},
    mochis::Mochi,
    server::{Body, bearer, whole},
    store::{Db, Document, Tx},
    token, words,
};
use api::{
    Time, TriggerId,
    mochis::Standing,
    triggers::{Event, Source, Trigger},
};
use http_body_util::BodyExt;
use hyper::{
    HeaderMap, Method, Request, Response, StatusCode,
    body::{Body as _, Incoming},
    header::{ALLOW, CACHE_CONTROL, HeaderName, HeaderValue, RETRY_AFTER},
};
use parking_lot::Mutex;
use ring::hmac;
use serde_json::json;
use std::{collections::HashMap, net::IpAddr, time::Duration};
use tokio::time::timeout;

pub const ROUTE: &str = "/hooks/mochi/";
const LARGEST: u64 = 1 << 20;
/// What is read of a body, and what the mochi is told of it.
const PREVIEW: usize = 8 << 10;
const TOLD: usize = 1200;
const PATIENCE: Duration = Duration::from_secs(10);
/// The same signed words are not taken twice in this time.
const REPLAY: Duration = Duration::from_secs(15 * 60);
/// How long one is remembered that names itself.
const NAMED: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// The places where a body is read, each with how many are at once.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Place {
    /// All that sent the secret, or all that signed.
    All {
        signed: bool,
    },
    Of(TriggerId, bool),
    From(IpAddr),
    OfFrom(TriggerId, IpAddr),
}

impl Place {
    fn holds(self) -> usize {
        match self {
            Self::All { .. } => 16,
            Self::Of(_, true) => 6,
            Self::Of(_, false) => 2,
            Self::From(_) => 4,
            Self::OfFrom(..) => 2,
        }
    }
}

#[derive(Default)]
pub struct Readers(Mutex<HashMap<Place, usize>>);

/// A body that is being read.
struct Reading {
    app: &'static App,
    places: Vec<Place>,
}

impl Reading {
    fn begin(app: &'static App, id: TriggerId, signed: bool, from: IpAddr) -> Option<Self> {
        let mut places = vec![Place::All { signed }, Place::Of(id, signed)];
        if signed {
            places.extend([Place::From(from), Place::OfFrom(id, from)]);
        }
        let mut readers = app.readers.0.lock();
        if places.iter().any(|place| readers.get(place).is_some_and(|here| *here >= place.holds())) {
            return None;
        }
        for place in &places {
            *readers.entry(*place).or_default() += 1;
        }
        Some(Self { app, places })
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        let mut readers = self.app.readers.0.lock();
        for place in &self.places {
            if let Some(here) = readers.get_mut(place) {
                *here -= 1;
            }
        }
        readers.retain(|_, here| *here > 0);
    }
}

/// What it says to whoever calls: a number, and nothing about the mochi.
struct Said(StatusCode, Option<(HeaderName, HeaderValue)>);

impl From<StatusCode> for Said {
    fn from(status: StatusCode) -> Self {
        Self(status, None)
    }
}

impl Said {
    fn once(status: StatusCode) -> Self {
        Self(status, Some((CACHE_CONTROL, HeaderValue::from_static("no-store"))))
    }

    fn later(status: StatusCode, wait: Duration) -> Self {
        let seconds = wait.as_millis().div_ceil(1000) as u64;
        Self(status, Some((RETRY_AFTER, HeaderValue::from(seconds.max(1)))))
    }
}

pub async fn answer(app: &'static App, request: Request<Incoming>, from: IpAddr) -> Response<Body> {
    let Said(status, header) = match hear(app, request, from).await {
        Ok(said) => said,
        Err(error) => {
            log!("a webhook: {error:?}");
            StatusCode::INTERNAL_SERVER_ERROR.into()
        }
    };
    let mut answer = Response::new(whole(""));
    *answer.status_mut() = status;
    answer.headers_mut().extend(header.map(|(name, value)| (Some(name), value)));
    answer
}

/// One that is on, of a mochi that is still there.
fn live(db: &Db, id: TriggerId) -> Result<Option<Trigger>> {
    let trigger = db.find::<Trigger>(id)?.filter(|it| it.own.enabled && it.own.source == Source::Webhook);
    let Some(trigger) = trigger else { return Ok(None) };
    let mochi = db.find::<Mochi>(trigger.own.agent_id)?;
    Ok(mochi.filter(|mochi| mochi.profile.own.status != Standing::Archived).map(|_| trigger))
}

/// A signature as GitHub makes one, if it looks like one.
fn signature(headers: &HeaderMap) -> Option<String> {
    let said = headers.get("x-hub-signature-256")?.to_str().ok()?.to_lowercase();
    let signature = said.strip_prefix("sha256=")?;
    (signature.len() == 64 && signature.bytes().all(|byte| byte.is_ascii_hexdigit())).then(|| signature.into())
}

async fn hear(app: &'static App, request: Request<Incoming>, from: IpAddr) -> Result<Said> {
    let id = request.uri().path()[ROUTE.len()..].parse::<TriggerId>();
    let Ok(id) = id else { return Ok(StatusCode::NOT_FOUND.into()) };
    if app.read(|view| live(view, id))?.is_none() {
        return Ok(StatusCode::NOT_FOUND.into());
    }
    if request.method() != Method::POST {
        return Ok(Said(StatusCode::METHOD_NOT_ALLOWED, Some((ALLOW, HeaderValue::from_static("POST")))));
    }
    let Some(secret) = app.mcp.safe.trigger(id) else { return Ok(StatusCode::UNAUTHORIZED.into()) };
    let headers = request.headers().clone();
    let given = [bearer(&headers), headers.get("x-boite-secret").and_then(|value| value.to_str().ok())];
    let is_known = given.into_iter().flatten().any(|given| token::hash(given) == token::hash(&secret));
    let signature = signature(&headers).filter(|_| !is_known);
    if !is_known && signature.is_none() {
        return Ok(StatusCode::UNAUTHORIZED.into());
    }
    let Some(_reading) = Reading::begin(app, id, signature.is_some(), from) else {
        return Ok(StatusCode::TOO_MANY_REQUESTS.into());
    };
    let key = signature.is_some().then(|| hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes()));
    let (preview, signed) = match timeout(PATIENCE, read(request.into_body(), key.as_ref())).await {
        Ok(Ok(read)) => read,
        Ok(Err(status)) => return Ok(status.into()),
        Err(_) => return Ok(StatusCode::REQUEST_TIMEOUT.into()),
    };
    // How long it takes to compare what stands for them says nothing of the signature.
    if signature.as_ref().map(token::hash) != signed.as_ref().map(token::hash) {
        return Ok(StatusCode::UNAUTHORIZED.into());
    }
    let requests = names(id, &headers, signature.as_deref());
    let event = event(&headers, &preview, &secret);
    app.write(|tx| {
        // The body took its time, and its person may have closed it, or changed what opens it.
        let Some(trigger) = live(tx, id)? else { return Ok(StatusCode::NOT_FOUND.into()) };
        if tx.app.mcp.safe.trigger(id) != Some(secret) {
            return Ok(StatusCode::UNAUTHORIZED.into());
        }
        take(tx, &trigger, event, requests)
    })
}

/// The start of a body, and its signature under the key.
async fn read(mut body: Incoming, key: Option<&hmac::Key>) -> Result<(Vec<u8>, Option<String>), StatusCode> {
    if body.size_hint().lower() > LARGEST {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    let (mut start, mut long, mut signing) = (vec![], 0, key.map(hmac::Context::with_key));
    while let Some(piece) = body.frame().await {
        let Ok(piece) = piece.map_err(|_| StatusCode::BAD_REQUEST)?.into_data() else { continue };
        long += piece.len() as u64;
        if long > LARGEST {
            return Err(StatusCode::PAYLOAD_TOO_LARGE);
        }
        if let Some(signing) = &mut signing {
            signing.update(&piece);
        }
        start.extend_from_slice(&piece[..piece.len().min(PREVIEW - start.len())]);
    }
    Ok((start, signing.map(|signing| token::hex(signing.sign()))))
}

/// A name this delivery is known by, and how long it is.
struct Delivery {
    name: String,
    kept: Duration,
}

/// What a delivery is known by: what it signed, and the name it gives itself.
fn names(id: TriggerId, headers: &HeaderMap, signature: Option<&str>) -> Vec<Delivery> {
    let named = headers.get("x-github-delivery").or_else(|| headers.get("idempotency-key"));
    let named = named.and_then(|name| name.to_str().ok()).map(str::trim).filter(|name| {
        let is_plain = |letter: char| letter.is_ascii_alphanumeric() || "_.:-".contains(letter);
        (1..=128).contains(&name.len()) && name.chars().all(is_plain)
    });
    let signed = signature.map(|signature| Delivery { name: format!("webhook-signed:{id}:{signature}"), kept: REPLAY });
    // The Boite before this one gave it the same name.
    let named = named
        .map(|name| Delivery { name: format!("webhook:{}", token::hash(json!([id, name]).to_string())), kept: NAMED });
    signed.into_iter().chain(named).collect()
}

fn event(headers: &HeaderMap, body: &[u8], secret: &str) -> Event {
    let name = headers.get("x-github-event").and_then(|name| name.to_str().ok()).filter(|name| {
        (1..=60).contains(&name.len()) && name.bytes().all(|byte| byte.is_ascii_alphabetic() || byte == b'_')
    });
    let summary = String::from_utf8_lossy(body).replace(secret, "[redacted]");
    Event::Webhook { summary: words::start(&summary, TOLD), event_name: name.map(String::from) }
}

/// Wakes the mochi, unless this came before, comes too soon, or finds another that waits.
fn take(tx: &mut Tx, trigger: &Trigger, event: Event, deliveries: Vec<Delivery>) -> Result<Said> {
    let held = Held::of(tx, trigger.id)?;
    for Delivery { name, kept } in &deliveries {
        let last = tx.one::<Time>("SELECT at FROM requests WHERE id = ?1", [name])?;
        if held.knows(name) || last.is_some_and(|last| last + *kept > tx.now) {
            return Ok(Said::once(StatusCode::CONFLICT));
        }
    }
    let wait = held.closed_for(trigger, tx.now);
    if !wait.is_zero() {
        return Ok(Said::later(StatusCode::TOO_MANY_REQUESTS, wait));
    }
    if held.is_waiting() {
        return Ok(Said::later(StatusCode::SERVICE_UNAVAILABLE, Duration::from_secs(10)));
    }
    caught(tx, trigger, event, deliveries.into_iter().map(|delivery| delivery.name).collect())?;
    Ok(Said::once(StatusCode::ACCEPTED))
}
