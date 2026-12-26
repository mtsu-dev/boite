//! The app of the owner is connected to two machines of which one does not reach the other: it carries what they ask of
//! each other, and the answers. It is trusted with neither. Every question and every answer is signed by the machine that
//! says it, and what goes between two machines of a group is sealed too.

use super::{
    ask::{self, LARGEST, LARGEST_ANSWER, PEER, ROUTE, Reply, Said, named},
    links,
    roster::Member,
    seal::{Answer, SEALED, SIGNATURE},
};
use crate::{
    App,
    error::{Error, Result, refuse},
    hub::{ClientId, Frame, To},
    keys,
    router::{Ctx, Routes},
    token, web,
};
use anyhow::{Context, ensure};
use api::{
    DONE, Done,
    talk::{Carried, Carry, Forward, ForwardParams, Register, RegisterParams, Reply as AnswerFor, ReplyParams},
};
use hyper::{Request, StatusCode, header::CONTENT_TYPE};
use parking_lot::Mutex;
use serde_json::value::RawValue;
use std::{collections::HashMap, time::Duration};
use tokio::{sync::oneshot, time::timeout};

/// How many questions wait for an app at most.
const MOST: usize = 32;
const LEFT: &str = "owner app connection closed";

/// The clients that carry for this machine.
#[derive(Default)]
pub struct Carriers {
    /// By the machine they reach. The one that came last is asked.
    apps: Mutex<HashMap<String, Vec<ClientId>>>,
    waiting: Mutex<HashMap<String, Waiting>>,
}

/// A question on its way.
struct Waiting {
    to: String,
    by: ClientId,
    answer: oneshot::Sender<Result<Carried, &'static str>>,
}

pub fn routes(routes: &mut Routes) {
    routes.call::<Register, _>(register);
    routes.call::<Forward, _>(forward);
    routes.call::<AnswerFor, _>(reply);
}

async fn register(Ctx { app, client, .. }: Ctx, RegisterParams { core_id, enabled }: RegisterParams) -> Result<Done> {
    let carriers = &app.group.carriers;
    if app.read(|view| links::machine(view, &core_id)).is_err() {
        refuse!("coreId: expected a machine trusted for coordination");
    }
    if !enabled {
        carriers.end(|to, by| *to == core_id && by == client, "owner app disconnected from this machine");
        return Ok(DONE);
    }
    let is_new = {
        let mut apps = carriers.apps.lock();
        let is_new = !apps.values().flatten().any(|known| *known == client);
        let known = apps.entry(core_id).or_default();
        if !known.contains(&client) {
            known.push(client);
        }
        is_new
    };
    if is_new {
        let gone = app.hub.lock().departure(client);
        host::task::spawn(async move {
            gone.await;
            app.group.carriers.end(|_, by| by == client, LEFT);
        });
    }
    Ok(DONE)
}

/// What another machine asks, brought by a client. It is believed as if that machine had come itself, and no more.
async fn forward(Ctx { app, .. }: Ctx, ForwardParams { core_id, body, signature }: ForwardParams) -> Result<Carried> {
    let wrong = |expected: &str| Err(Error::Invalid(expected.into()));
    if core_id.trim().is_empty() || core_id.len() > 100 {
        return wrong("coreId: expected 1 to 100 characters");
    }
    if body.len() > LARGEST {
        return wrong("body: expected at most 262144 bytes");
    }
    if signature.len() > 1000 {
        return wrong("signature: expected at most 1000 characters");
    }
    let Said { status, body, signature } = match ask::listen(app, &core_id, &signature, body.as_bytes()) {
        Ok(heard) => heard.answer(app).await,
        Err(refusal) => refusal,
    };
    Ok(Carried { status: status.as_u16(), body: String::from_utf8_lossy(&body).into_owned(), signature })
}

async fn reply(Ctx { app, client, .. }: Ctx, ReplyParams { request_id, response }: ReplyParams) -> Result<Done> {
    let mut waiting = app.group.carriers.waiting.lock();
    if waiting.get(&request_id).is_none_or(|waiting| waiting.by != client) {
        refuse!("requestId: expected a request sent to this owner connection");
    }
    let is_whole = (100..600).contains(&response.status)
        && response.body.len() <= LARGEST_ANSWER
        && response.signature.len() <= 1000;
    if !is_whole {
        return Err(Error::Invalid(format!(
            "response: expected HTTP status, body up to {LARGEST_ANSWER} bytes and signature up to 1000 characters"
        )));
    }
    if let Some(waiting) = waiting.remove(&request_id) {
        // Whoever asked may have given up.
        let _ = waiting.answer.send(Ok(response));
    }
    Ok(DONE)
}

/// Some machine may be trusted no longer.
pub fn settle(app: &'static App) {
    let known = |id: &str| app.read(|view| links::machine(view, id)).is_ok();
    let to = app.group.carriers.apps.lock().keys().cloned().collect::<Vec<_>>();
    for gone in to.into_iter().filter(|id| !known(id)) {
        app.group.carriers.end(|to, _| *to == gone, "machine permission revoked");
    }
}

impl Carriers {
    /// Whether an app reaches this machine.
    pub fn reach(&self, id: &str) -> bool {
        self.apps.lock().contains_key(id)
    }

    /// Those of the clients carry no longer, and what they were asked for comes to nothing.
    fn end(&self, is_it: impl Fn(&String, ClientId) -> bool, why: &'static str) {
        self.apps.lock().retain(|to, clients| {
            clients.retain(|client| !is_it(to, *client));
            !clients.is_empty()
        });
        let gone = self.waiting.lock().extract_if(|_, waiting| is_it(&waiting.to, waiting.by)).collect::<Vec<_>>();
        for (_, waiting) in gone {
            let _ = waiting.answer.send(Err(why));
        }
    }
}

/// The place of a question among those that wait, for as long as somebody wants its answer.
struct Place<'a>(&'a Carriers, String);

impl Drop for Place<'_> {
    fn drop(&mut self) {
        self.0.waiting.lock().remove(&self.1);
    }
}

/// One question for a machine as it goes there: sealed within a group, and signed for all to read otherwise.
struct Question<'a> {
    to: &'a Member,
    nonce: String,
    body: Vec<u8>,
    signature: String,
    answer: Option<Answer>,
}

impl<'a> Question<'a> {
    fn new(app: &App, to: &'a Member, operation: &str, payload: Box<RawValue>) -> anyhow::Result<Self> {
        let id = &to.card.core_id;
        let ahead = app.group.peers.lock().get(id).map_or(0, |peer| peer.ahead);
        let asked = ask::Asked::new(app, id, ahead, operation, payload);
        let nonce = asked.nonce.clone();
        if to.is_linked() {
            let body = serde_json::to_string(&asked)?;
            let signature = app.keys.sign(&body);
            return Ok(Self { to, nonce, body: body.into(), signature, answer: None });
        }
        let (body, answer) = asked.seal(app, &to.card.sealed).map_err(Error::into_anyhow)?;
        Ok(Self { to, nonce, body, signature: SEALED.into(), answer: Some(answer) })
    }

    /// What was answered, if it was the machine that did.
    fn read(&self, status: StatusCode, body: &[u8], signature: &str) -> anyhow::Result<(StatusCode, Reply)> {
        let key = &self.to.card.public_key;
        let plain = String::from_utf8_lossy(body);
        let is_signed = match &self.answer {
            Some(_) => signature == SEALED,
            None => keys::vouched(key, &plain, signature),
        };
        let why: String = plain.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect();
        ensure!(is_signed, "{status}: {why}");
        let reply = match &self.answer {
            Some(answer) => Reply::read(key, &answer.open(body).map_err(Error::into_anyhow)?, &self.nonce)?,
            None => Reply::of(&plain, &self.nonce)?,
        };
        Ok((status, reply))
    }
}

/// Asks a linked machine at its address, or through the app that carries for it.
pub async fn put(
    app: &'static App,
    to: &Member,
    operation: &str,
    payload: Box<RawValue>,
    limit: Duration,
) -> anyhow::Result<(StatusCode, Reply)> {
    let id = &to.card.core_id;
    let link = app.read(|view| links::find(view, id)).map_err(Error::into_anyhow)?.context("it is linked no longer")?;
    if link.via_client == Some(true) || app.group.carriers.reach(id) {
        return carry(app, to, operation, payload, limit).await;
    }
    let question = Question::new(app, to, operation, payload)?;
    let request = Request::post(format!("{}{ROUTE}", link.url))
        .header(CONTENT_TYPE, "application/json")
        .header(PEER, &app.keys.id)
        .header(SIGNATURE, &question.signature)
        .body(question.body.clone())?;
    let (head, body) = web::member(request, limit, LARGEST_ANSWER).await?.into_parts();
    question.read(head.status, &body, named(&head.headers, SIGNATURE))
}

/// Has an app of the owner carry a question.
pub async fn carry(
    app: &'static App,
    to: &Member,
    operation: &str,
    payload: Box<RawValue>,
    limit: Duration,
) -> anyhow::Result<(StatusCode, Reply)> {
    let (id, carriers) = (&to.card.core_id, &app.group.carriers);
    let by = carriers.apps.lock().get(id).and_then(|apps| apps.last().copied());
    let by = by.context("open the owner app connected to both machines to read this client")?;
    let question = Question::new(app, to, operation, payload)?;
    let (answer, answered) = oneshot::channel();
    let place = Place(carriers, token::new());
    {
        let mut waiting = carriers.waiting.lock();
        ensure!(waiting.len() < MOST, "too many agent requests are waiting for the owner app");
        waiting.insert(place.1.clone(), Waiting { to: id.clone(), by, answer });
    }
    let carried = Carry {
        request_id: place.1.clone(),
        from_core_id: app.keys.id.clone(),
        to_core_id: id.clone(),
        body: String::from_utf8(question.body.clone())?,
        signature: question.signature.clone(),
    };
    app.hub.lock().send(To::Client(by), Frame::event(&carried));
    let said = timeout(limit, answered).await;
    let said =
        said.with_context(|| format!("owner app did not relay the request within {} seconds", limit.as_secs()))?;
    let Carried { status, body, signature } = said.context(LEFT)?.map_err(anyhow::Error::msg)?;
    question.read(StatusCode::from_u16(status)?, body.as_bytes(), &signature)
}
