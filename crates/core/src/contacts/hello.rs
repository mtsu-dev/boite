//! How a machine that calls a contact says who it is, before anything else: a hello of its own, signed, in the headers
//! of the call. The one that is called knows its keys already.

use super::{Known, ask, find, follow, handover, is_carried, is_on, link};
use crate::{
    App,
    error::{Error, Result, log},
    group::{
        ask::{PEER, named},
        seal::SIGNATURE,
    },
    keys,
    server::{Body, text},
    store::{Tx, View},
    token,
};
use api::{Time, contacts::Role};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD as BASE64};
use hyper::{
    Request, Response, StatusCode,
    body::Incoming,
    header::{HeaderMap, HeaderValue, ORIGIN},
    http::request::Builder,
};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use yawc::{Options, WebSocket};

const HELLO: &str = "x-boite-hello";
/// Only asks who answers here: no link follows.
const PROBE: &str = "x-boite-probe";
/// Whoever calls only looks for a contact that it has already.
const RESUME: &str = "x-boite-resume";
const REFUSAL: &str = "x-boite-refusal";
const CLOCK: &str = "x-boite-clock";
const PROOF: &str = "x-boite-clock-proof";
/// What is signed for one purpose passes for nothing else.
const SAYS_HELLO: &str = "boite-contact-hello\n";
const SAYS_NO: &str = "boite-contact-refusal\n";
const SAYS_WHEN: &str = "boite-contact-clock\n";
const SAYS_WHO: &str = "boite-contact-proof\n";
const LONGEST: usize = 4096;

#[derive(Serialize, Deserialize)]
struct Hello {
    v: u8,
    from: String,
    to: String,
    #[serde(default)]
    at: Time,
    #[serde(default)]
    nonce: String,
}

/// What a call is for.
#[derive(Clone, Copy, PartialEq)]
pub enum Call {
    /// A link is to stay open.
    Link,
    /// Whoever is called proves who it is, and nothing more comes of it.
    Probe,
    /// The same, of one that knows this machine already.
    Resume,
}

/// Says who calls. Gives the hello too, for what the answer proves is about that one.
pub fn say(app: &App, known: &Known, call: Call) -> Result<(Builder, String)> {
    let at = Time(Time::now().0 + ask::ahead(app, &known.core_id));
    let hello = Hello { v: 1, from: app.keys.id.clone(), to: known.core_id.clone(), at, nonce: token::new() };
    let hello = serde_json::to_string(&hello)?;
    let flag = |is_set: bool| if is_set { "1" } else { "0" };
    let request = Request::builder()
        .header(PEER, &app.keys.id)
        .header(HELLO, BASE64.encode(&hello))
        .header(PROBE, flag(call != Call::Link))
        .header(RESUME, flag(call == Call::Resume))
        .header(SIGNATURE, app.keys.sign(&format!("{SAYS_HELLO}{hello}")));
    Ok((request, hello))
}

/// Whether what whoever answered signed is this hello, with the key of that contact.
pub fn proves(known: &Known, hello: &str, signature: &str) -> bool {
    keys::vouched(&known.public_key, &format!("{SAYS_WHO}{hello}"), signature)
}

/// The time at a contact that refused a hello for its date, if it is the contact who says so.
pub fn time_there(known: &Known, hello: &str, said: &str) -> Option<Time> {
    let said = |name: &str| {
        said.lines().find_map(|line| {
            let (header, value) = line.split_once(':')?;
            header.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    };
    let now = said(CLOCK)?;
    let signed = format!("{SAYS_WHEN}{hello}\n{now}");
    keys::vouched(&known.public_key, &signed, said(PROOF)?).then(|| now.parse().ok().map(Time))?
}

/// A contact calls. Whoever it does not turn out to be is refused in plain words.
pub fn greet(app: &'static App, mut request: Request<Incoming>, door: watch::Receiver<()>) -> Response<Body> {
    let headers = request.headers();
    let from = named(headers, PEER).to_string();
    let is_open = !headers.contains_key(ORIGIN) && app.read(|view| Ok(is_on(view))).unwrap_or_default();
    if !is_open {
        return text(StatusCode::FORBIDDEN, "forbidden");
    }
    let Ok(known) = app.read(|view| find(view, &from)) else { return text(StatusCode::FORBIDDEN, "forbidden") };
    let is_stranger = known.is_none();
    let expected = || {
        let seat = |view: &View| Ok(follow::seat(app, view, &from)?.or(handover::expected(view, app, &from)?));
        app.read(seat).ok().flatten()
    };
    let is_known_only = named(headers, RESUME) == "1";
    let known = known.or_else(|| if is_known_only { None } else { expected() });
    let Some(known) = known.filter(|known| known.role == Role::Host) else {
        return unknown(app, headers, &from, is_stranger);
    };
    if !is_carried(&known) {
        return text(StatusCode::FORBIDDEN, "forbidden");
    }
    let hello = said(headers);
    if let Err(error) = check(app, &known, &hello, named(headers, SIGNATURE)) {
        return refused(app, &hello, &error);
    }
    let arrives = |tx: &mut Tx| {
        follow::seated(tx, &from)?;
        handover::arrived(tx, &from, None)
    };
    if is_stranger && let Err(error) = app.write(arrives) {
        log!("contacts: {from} could not be followed: {error:?}");
        return text(StatusCode::FORBIDDEN, "forbidden");
    }
    let proof = is_probe(headers).then(|| app.keys.sign(&format!("{SAYS_WHO}{hello}")));
    let options = Options::default().with_limits(link::LARGEST, link::LARGEST).without_compression();
    match WebSocket::upgrade_with_options(&mut request, options) {
        Ok((response, socket)) => {
            host::task::spawn(async move {
                if let Ok(socket) = socket.await {
                    match proof {
                        Some(proof) => link::prove(socket, proof).await,
                        None => link::stay(app, &from, socket, Role::Host, Some(door)).await,
                    }
                }
            });
            response.map(|_| Body::default())
        }
        Err(_) => text(StatusCode::BAD_REQUEST, "this path is for WebSocket connections"),
    }
}

fn is_probe(headers: &HeaderMap) -> bool {
    named(headers, PROBE) == "1"
}

/// The text of the hello, empty when there is none.
fn said(headers: &HeaderMap) -> String {
    let hello = Some(named(headers, HELLO)).filter(|hello| hello.len() <= LONGEST);
    let hello = hello.and_then(|hello| BASE64.decode(hello).ok());
    hello.and_then(|hello| String::from_utf8(hello).ok()).unwrap_or_default()
}

fn check(app: &App, known: &Known, hello: &str, signature: &str) -> Result<()> {
    if hello.is_empty() || !keys::vouched(&known.public_key, &format!("{SAYS_HELLO}{hello}"), signature) {
        return Err(Error::Refused("signature: expected the contact's key to sign the hello".into()));
    }
    let hello = serde_json::from_str::<Hello>(hello).map_err(|_| Error::Refused("invalid hello".into()))?;
    if hello.v != 1 || hello.from != known.core_id || hello.to != app.keys.id {
        return Err(Error::Refused("hello: expected v 1, from the dialling contact, to this core".into()));
    }
    ask::fresh(app, &known.core_id, &hello.nonce, hello.at)
}

/// Why a contact is not let in. One whose clock is off hears the time here, signed for this very hello.
fn refused(app: &App, hello: &str, error: &Error) -> Response<Body> {
    let problem = error.problem();
    let mut response = text(StatusCode::FORBIDDEN, "");
    if let Some(now) = problem.data.as_ref().and_then(|data| data["clock"].as_i64()) {
        let proof = app.keys.sign(&format!("{SAYS_WHEN}{hello}\n{now}"));
        put(&mut response, CLOCK, &now.to_string());
        put(&mut response, PROOF, &proof);
    }
    response.map(|_| crate::server::whole(problem.message))
}

/// Whoever this machine does not know hears that from it, signed: they may forget it then, which they would not on the
/// word of something in between.
fn unknown(app: &App, headers: &HeaderMap, from: &str, is_stranger: bool) -> Response<Body> {
    let mut response = text(StatusCode::FORBIDDEN, "not a contact that dials this core");
    let hello = said(headers);
    let is_for_us = |hello: Hello| hello.v == 1 && hello.from == from && hello.to == app.keys.id;
    if is_stranger && is_probe(headers) && serde_json::from_str(&hello).is_ok_and(is_for_us) {
        put(&mut response, REFUSAL, &app.keys.sign(&format!("{SAYS_NO}{hello}")));
    }
    response
}

fn put(response: &mut Response<Body>, name: &'static str, value: &str) {
    let value = HeaderValue::from_str(value).expect("digits and base64 fit in a header");
    response.headers_mut().insert(name, value);
}
