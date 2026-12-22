//! What one machine asks of another, and how: [`ask`] on one side, [`hear`] on the other, and one table of all there is
//! to ask.
//!
//! A question is signed by the machine that asks and sealed for the one it goes to, so neither the way nor the address
//! has to be trusted. It is done once at most: whoever hears it twice, by two addresses or from somebody who listened,
//! answers the first. One that is asked again because its answer got lost is another question, so each of them has to
//! bear that.

use super::{
    absorb, heard, keep, notify,
    notify::{Delivered, Forwarded},
    roster,
    roster::{Member, Roster},
    seal,
};
use crate::{
    App,
    error::{Error, Result, log},
    moves::{self, parcel},
    policy,
    server::{Body, reply, whole},
    settings::there,
    talk::{abroad, read::Query},
    team::far::{here, news, threads, wire},
    token, web,
};
use anyhow::{Context, anyhow};
use api::{
    Empty, Time,
    agent::Spawned,
    letters::Letter,
    policy::Rule,
    talk::{Contact, Match, Transcript},
    team::{Models, ResultPage},
};
use bytes::Bytes;
use futures_util::{StreamExt, stream::FuturesUnordered};
use http_body_util::{BodyExt, Limited};
use hyper::{
    Request, Response, StatusCode,
    body::Incoming,
    header::{CACHE_CONTROL, CONTENT_TYPE, HeaderMap, ORIGIN},
};
use seal::{Answer, Way};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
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
const LARGEST: usize = 256 << 10;
const LARGEST_ANSWER: usize = 4 << 20;
/// How long an address has to answer, and how long before the next one is tried beside it.
pub const LIMIT: Duration = Duration::from_secs(8);
/// What a question comes to that another machine did not hear, for this one is out.
pub const OUT: &str = "This machine was removed from its group.";
const LATER: Duration = Duration::from_secs(1);
/// How far the clocks of two machines may be apart. One that is further is told the time, and says that one.
const APART: Duration = Duration::from_secs(60);
const CLOCK: &str = "clock";
const GONE: &str = "this machine was removed from the group";

/// Something a machine asks of another.
pub trait Operation {
    const NAME: &'static str;
    type Body: Serialize + DeserializeOwned;
    type Answer: Serialize + DeserializeOwned;
}

macro_rules! operations {
    ($($(#[$doc:meta])* $name:ident = $wire:literal, $body:ty => $answer:ty, $run:path;)+) => {
        $(
            $(#[$doc])*
            pub struct $name;

            impl Operation for $name {
                const NAME: &'static str = $wire;
                type Body = $body;
                type Answer = $answer;
            }
        )+

        async fn run(app: &'static App, from: Member, operation: &str, body: &str) -> Result<Box<RawValue>> {
            match operation {
                $($wire => {
                    let body = serde_json::from_str::<$body>(body);
                    let body = body.map_err(|error| Error::Invalid(format!("{operation}: {error}")))?;
                    Ok(to_raw_value(&$run(app, from, body).await?)?)
                })+
                _ => Err(Error::Refused(format!("This machine does not know {operation}. Update it."))),
            }
        }
    };
}

operations! {
    /// The list of the group: each side adds what the other knows.
    Sync = "group.sync", Roster => Told, sync;
    /// News for a device that is subscribed there.
    Push = "group.push", Forwarded => Delivered, notify::hear;
    /// The conversations there that agents may write to.
    Directory = "directory", Empty => Vec<Contact>, abroad::listed;
    /// Those of them that have some words.
    Search = "search", abroad::Words => Vec<Match>, abroad::searched;
    /// What was said in one.
    Read = "read", Query => Transcript, abroad::shown;
    /// A letter for one. Again, for how it stands.
    Deliver = "deliver", Letter => abroad::Receipt, abroad::receive;
    /// The same for a machine that sends each only once.
    #[expect(dead_code, reason = "this one sends it again")]
    Stands = "receipt", abroad::Sent => abroad::Receipt, abroad::stands;

    /// A child of a conversation here is to work there. Or whether it does.
    Start = "delegation.start", wire::Asked => Option<wire::Started>, here::start;
    /// How the children stand that work here for conversations there, and what they wrote.
    Report = "delegation.report", wire::Reports => news::Heard, news::heard;
    /// What a parent here says to its child there.
    Steer = "delegation.letter", wire::Words => wire::Receipt, here::letter;
    /// A page of what that child answered.
    Output = "delegation.read", wire::Page => ResultPage, here::read;
    /// Children there are to stop.
    Stop = "delegation.stop", wire::Stops => wire::Stopped, here::stop;
    /// Whether a child here that waited for its plan still is to go on.
    #[expect(dead_code, reason = "a core before this one asks it")]
    Resume = "delegation.resume", wire::GoesOn => wire::Allowed, here::goes_on;
    /// The models that a child could run on there.
    Catalog = "delegation.catalog", wire::Of => Models, here::catalog;
    /// An ordinary conversation is to start there.
    StartThread = "thread.start", wire::Brief => Spawned, threads::start;
    /// One step of a conversation on its way there.
    MoveThread = "thread.move", moves::Asked => moves::Answer, moves::hear;
    /// A mochi, all of it but its files.
    MoveMochi = "bot.move", parcel::Parcel => parcel::Answer, moves::hear_mochi;
    /// Those, ahead of it.
    MochiFiles = "bot.move.files", parcel::Files => parcel::Held, moves::files;

    /// How a setting stands there that an agent asks about.
    SettingRead = "setting.read", there::Which => there::Stand, there::read;
    /// It changed there.
    SettingChanged = "setting.changed", there::Stand => serde_json::Value, there::heard;
}

/// The list as it is after that, or that whoever answers just learnt it is out.
#[derive(Serialize, Deserialize, Default)]
pub struct Told {
    #[serde(default, skip_serializing_if = "api::none")]
    pub roster: Option<Roster>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub left: bool,
}

async fn sync(app: &'static App, from: Member, theirs: Roster) -> Result<Told> {
    theirs.check()?;
    let roster = app.write(|tx| absorb(tx, &from.card.core_id, &theirs))?;
    Ok(Told { left: roster.is_none(), roster })
}

#[derive(Serialize, Deserialize)]
struct Asked {
    from: String,
    to: String,
    at: Time,
    nonce: String,
    operation: String,
    #[serde(default, skip_serializing_if = "api::none")]
    payload: Option<Box<RawValue>>,
}

#[derive(Default, Serialize, Deserialize)]
struct Reply {
    nonce: String,
    #[serde(default, skip_serializing_if = "api::none")]
    result: Option<Box<RawValue>>,
    #[serde(default, skip_serializing_if = "api::none")]
    error: Option<String>,
    /// Whoever asked is out of the group.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    gone: bool,
    /// The time there, for one whose clock is off.
    #[serde(default, skip_serializing_if = "api::none")]
    now: Option<Time>,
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
        heard(app, id)?;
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
    let asked = Asked {
        from: own.clone(),
        to: to.clone(),
        at: Time(Time::now().0 + ahead),
        nonce: token::new(),
        operation: operation.into(),
        payload: Some(payload),
    };
    let text = seal::sign(&app.keys, "", &serde_json::to_string(&asked)?);
    let way = Way { from: own.clone(), to: to.clone() };
    let sealed = seal::seal(&text, &member.card.sealed, way, None).map_err(Error::into_anyhow)?;
    let ((body, answer), nonce) = (&sealed, &asked.nonce);
    let known = app.read(|view| roster(view)).map_err(Error::into_anyhow)?;
    let mut addresses = known.map_or_else(Vec::new, |roster| roster.addresses(to));
    addresses.sort_by_key(|address| Some(address) != last.as_ref());
    let tries = addresses.iter().map(|address| async move {
        let request = Request::post(format!("{address}{ROUTE}")).header(PEER, own).body(body.clone())?;
        let (status, text) = send(request, answer, limit).await?;
        let reply: Reply = serde_json::from_str(read(&member.card.public_key, "", &text)?)?;
        anyhow::ensure!(reply.nonce == *nonce, "it answers another question");
        Ok((address, status, reply))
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
    let way = Way { from: from.card.core_id.clone(), to: app.keys.id.clone() };
    let opened = seal::open(&body, &app.keys, way.clone(), None).and_then(|(text, answer)| {
        let asked: Asked = serde_json::from_str(read(&from.card.public_key, "", &text)?)?;
        let is_ours = asked.from == way.from && asked.to == way.to && asked.nonce.len() <= 100;
        if is_ours { Ok((asked, answer)) } else { Err(anyhow!("it is for another machine").into()) }
    });
    let Ok((asked, answer)) = opened else { return Err(refused("invalid signed message")) };
    let heard = Heard { from, asked, answer };
    let now = Time::now();
    if now.0.abs_diff(heard.asked.at.0) > APART.as_millis() as u64 {
        let reply = Reply { error: Some(CLOCK.into()), now: Some(now), ..Reply::default() };
        return Err(heard.sealed(app, StatusCode::CONFLICT, reply));
    }
    let said = format!("asked {} {}", heard.from.card.core_id, heard.asked.nonce);
    if !app.door.lock().is_new(said, heard.asked.at + APART) {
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
        let body = self.asked.payload.as_deref().map_or("null", RawValue::get);
        let done = match heard(app, &self.from.card.core_id) {
            Ok(()) => run(app, self.from.clone(), &self.asked.operation, body).await,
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
pub fn sealed(app: &App, status: StatusCode, kind: &str, reply: &impl Serialize, answer: &Answer) -> Response<Body> {
    let body = serde_json::to_string(reply).expect("an answer serialises");
    let body = answer.seal(&seal::sign(&app.keys, kind, &body)).expect("a text of any length can be sealed");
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
