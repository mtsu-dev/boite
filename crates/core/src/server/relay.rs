//! A way to another machine of the group for a client that does not reach it: this machine does, and passes on what the
//! two say to each other.
//!
//! It reads the hello, which says who the client is here and who it is there, and understands nothing after it. It
//! takes a message only once the last one is gone, so whoever reads slowly makes the other side wait, and not this one
//! remember.

use super::{Body, Server, reply, socket, strangers::Knock};
use crate::{Caller, artifacts::views, error::Error, group, hub::Frame, tickets, web};
use api::{PROTOCOL, browser, close, core::Hello};
use futures_util::{Sink, SinkExt, Stream, StreamExt};
use http_body_util::BodyExt;
use hyper::{
    Method, Request, Response, StatusCode,
    body::Incoming,
    header::{
        ACCEPT_RANGES, CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_SECURITY_POLICY,
        CONTENT_TYPE, ETAG, HeaderName, LAST_MODIFIED, RANGE, REFERRER_POLICY, X_CONTENT_TYPE_OPTIONS,
    },
};
use serde_json::{Value, json, value::to_raw_value};
use socket::{HELLO, LARGEST_HELLO, PING, Receiver, SILENCE, Sender, end, tell};
use std::{io, net::IpAddr, time::Duration};
use tokio::{
    sync::watch,
    time::{Instant, sleep_until, timeout},
};
use yawc::{Frame as WebFrame, OpCode, Options, WebSocket, close::CloseCode};

pub const ROUTE: &str = "/group/relay/";
/// Says to the other machine whether somebody on the way can read what the client says.
pub const LINK: &str = "x-boite-relayed-link";
const RPC: &str = "/rpc";
/// How long an address has to answer, and how long before the next one is tried beside it.
const LIMIT: Duration = Duration::from_secs(4);
const LATER: Duration = Duration::from_millis(250);
/// How long one side may take to read a message, which it holds back the other for.
const SLOW: Duration = Duration::from_secs(30);
const LARGEST: usize = 32 << 20;
/// What the client is told of a file.
const PASSED: [HeaderName; 11] = [
    ACCEPT_RANGES,
    CACHE_CONTROL,
    CONTENT_DISPOSITION,
    CONTENT_LENGTH,
    CONTENT_RANGE,
    CONTENT_SECURITY_POLICY,
    CONTENT_TYPE,
    ETAG,
    LAST_MODIFIED,
    REFERRER_POLICY,
    X_CONTENT_TYPE_OPTIONS,
];

/// Where a client wants to go.
pub struct Way {
    machine: String,
    addresses: Vec<String>,
    path: String,
}

pub async fn answer(
    server: &'static Server,
    request: Request<Incoming>,
    from: IpAddr,
    door: watch::Receiver<()>,
) -> Response<Body> {
    let not_found = || reply(StatusCode::NOT_FOUND, &json!({ "error": "not found" }));
    let whole = request.uri().path_and_query().map_or("", |path| path.as_str());
    let Some((machine, path)) = whole[ROUTE.len()..].split_once('/') else { return not_found() };
    let Ok(Some(addresses)) = server.app.read(|view| group::way(view, machine)) else { return not_found() };
    let way = Way { machine: machine.into(), addresses, path: format!("/{path}") };
    if way.path == RPC || way.path.starts_with(browser::STREAM) {
        return socket::upgrade(server, request, from, door, Some(way));
    }
    if ![tickets::ROUTE, views::ROUTE].iter().any(|route| way.path.starts_with(route)) {
        return not_found();
    }
    if ![Method::GET, Method::HEAD].contains(request.method()) {
        return reply(StatusCode::METHOD_NOT_ALLOWED, &json!({ "error": "This path has no such method." }));
    }
    file(&way, &request)
        .await
        .unwrap_or_else(|_| reply(StatusCode::BAD_GATEWAY, &json!({ "error": "that machine does not answer" })))
}

/// The ticket in its path is what opens it, there as here.
async fn file(way: &Way, request: &Request<Incoming>) -> anyhow::Result<Response<Body>> {
    let answer = way.first(|to| async move {
        let mut asked = Request::builder().method(request.method()).uri(to);
        if let Some(range) = request.headers().get(RANGE) {
            asked = asked.header(RANGE, range);
        }
        timeout(LIMIT, web::dial(asked.body(vec![])?, None)).await?
    });
    let (mut head, body) = answer.await?.into_parts();
    let given = std::mem::take(&mut head.headers);
    head.headers.extend(PASSED.into_iter().filter_map(|name| Some((name.clone(), given.get(name)?.clone()))));
    Ok(Response::from_parts(head, body.map_err(io::Error::other).boxed_unsync()))
}

impl Way {
    /// What `ask` gets from the first address of the machine that answers.
    async fn first<T, F: Future<Output = anyhow::Result<T>>>(&self, ask: impl Fn(String) -> F) -> anyhow::Result<T> {
        let tries = self.addresses.iter().map(|address| ask(format!("{address}{}", self.path)));
        group::first(tries.collect(), LATER).await.unwrap_or_else(|| Err(anyhow::anyhow!("it has no address")))
    }

    async fn open(&self, link: &str) -> anyhow::Result<WebSocket<web::Stream>> {
        self.first(|to| async move {
            let open = async {
                let stream = web::connect(&to.parse()?, None).await?;
                let options = Options::default().with_limits(LARGEST, LARGEST).without_compression();
                let request = Request::builder().header(LINK, link);
                anyhow::Ok(WebSocket::handshake_with_request(to.parse()?, stream, options, request).await?)
            };
            timeout(LIMIT, open).await?
        })
        .await
    }
}

/// How a connection ends: the code, the reason, and what the client is told before.
type End = (u16, String, Option<Frame>);

/// Takes a client to the other machine and back until one of them has enough.
pub async fn converse(
    server: &'static Server,
    way: Way,
    mut to: Sender,
    mut from: Receiver,
    knock: Option<Knock>,
    is_sealed: bool,
    door: watch::Receiver<()>,
) {
    let ending = server.app.ending.subscribe();
    let (key, hello) = match greet(server, &way, &mut from).await {
        Ok(greeted) => greeted,
        Err((code, reason, answer)) => {
            if let Some(knock) = &knock {
                knock.refused().await;
            }
            if let Some(answer) = answer {
                tell(&mut to, answer).await;
            }
            return end(&mut to, code, &reason).await;
        }
    };
    drop(knock);
    let Ok(far) = way.open(if is_sealed { "encrypted" } else { "plain" }).await else {
        if let Some((id, _)) = &hello {
            let away = Error::Unavailable("That machine does not answer.".into());
            tell(&mut to, refusal(id, away)).await;
        }
        return end(&mut to, close::OVERLOADED, "That machine does not answer.").await;
    };
    let (mut far_to, mut far_from) = far.split();
    if let Some((_, hello)) = hello
        && far_to.send(WebFrame::text(hello.to_string())).await.is_err()
    {
        return end(&mut to, close::OVERLOADED, "That machine hung up.").await;
    }
    let (code, reason) = tokio::select! {
        ended = pass(&mut from, &mut far_to) => ended,
        ended = pass(&mut far_from, &mut to) => ended,
        ended = watch(server, &way, key.as_deref(), door) => ended,
    };
    // The one that ended it is not there to hear it any more.
    let _ = far_to.send(WebFrame::close(CloseCode::from(code), &*reason)).await;
    let _ = far_to.close().await;
    end(&mut to, code, &reason).await;
    drop(ending);
}

/// Who the client is here. Gives what it is recognised by, and its hello as the other machine is to hear it, with the
/// id of that. The pictures of a browser come on a connection without one.
async fn greet(
    server: &Server,
    way: &Way,
    from: &mut Receiver,
) -> Result<(Option<String>, Option<(Value, Value)>), End> {
    if way.path != RPC {
        return Ok((None, None));
    }
    let unknown = || (close::UNAUTHORIZED, "The first message has to be a hello.".to_string(), None);
    let frame = timeout(HELLO, from.next()).await.ok().flatten().filter(|frame| frame.payload().len() <= LARGEST_HELLO);
    let mut hello: Value = frame.and_then(|frame| serde_json::from_slice(frame.payload()).ok()).ok_or_else(unknown)?;
    if hello["method"] != "hello" || hello["id"].is_null() {
        return Err(unknown());
    }
    let id = hello["id"].clone();
    let refused = |code, error: Error| Err((code, error.problem().message, Some(refusal(&id, error))));
    if hello["params"]["protocolVersion"] != PROTOCOL {
        let apart = Error::Invalid("This client and this core are too far apart. Update the older one.".into());
        return refused(close::PROTOCOL_MISMATCH, apart);
    }
    let relay = hello["params"].as_object_mut().and_then(|params| params.remove("relay")).unwrap_or_default();
    let mut here = json!({ "protocolVersion": PROTOCOL, "client": hello["params"]["client"] });
    let proof = if relay.is_string() { "token" } else { "device" };
    here[proof] = relay;
    let known = serde_json::from_value::<Hello>(here).map_err(|error| Error::Invalid(format!("hello.relay: {error}")));
    match known.and_then(|here| server.whose(&here)) {
        Ok(known) if !matches!(known.caller, Caller::Agent(_)) => Ok((Some(known.key), Some((id, hello)))),
        // It is this machine that has a proof for it, and not the other one that turned it away.
        Err(error) if error.problem().data.is_some() => refused(close::UNAUTHORIZED, error),
        _ => refused(1008, Error::Refused("This machine passes on nothing for a client it does not know.".into())),
    }
}

fn refusal(id: &Value, error: Error) -> Frame {
    let id = to_raw_value(id).expect("a value serialises");
    Frame::answer(&id, &Err::<(), _>(error))
}

/// Passes on what one side says, and asks the other whether it is still there. Gives how that ended.
async fn pass(
    from: &mut (impl Stream<Item = WebFrame> + Unpin),
    to: &mut (impl Sink<WebFrame> + Unpin),
) -> (u16, String) {
    let mut ping_at = Instant::now() + PING;
    let mut silent_at = Instant::now() + SILENCE;
    let away = |why: &str| (close::OVERLOADED, why.to_string());
    loop {
        let next = tokio::select! {
            biased;
            frame = from.next() => {
                let Some(frame) = frame else { return away("The other side is gone.") };
                silent_at = Instant::now() + SILENCE;
                match frame.opcode() {
                    OpCode::Close => {
                        let code = frame.close_code().filter(|code| code.is_allowed()).map_or(1011, u16::from);
                        return (code, frame.close_reason().ok().flatten().unwrap_or_default().into());
                    }
                    OpCode::Ping | OpCode::Pong => continue,
                    _ => frame,
                }
            }
            () = sleep_until(ping_at) => {
                ping_at = Instant::now() + PING;
                WebFrame::ping("boite")
            }
            () = sleep_until(silent_at) => return away("The other side went silent."),
        };
        if !timeout(SLOW, to.send(next)).await.is_ok_and(|sent| sent.is_ok()) {
            return away("The other side does not follow.");
        }
    }
}

/// Until the client is sent away, the other machine leaves the group, or this one ends.
async fn watch(server: &'static Server, way: &Way, key: Option<&str>, mut door: watch::Receiver<()>) -> (u16, String) {
    let (mut changed, mut ending) = (group::changes(server.app), server.app.ending.subscribe());
    loop {
        tokio::select! {
            _ = changed.changed() => {}
            _ = door.changed() => return (close::ENDING, "This way is closed.".into()),
            _ = ending.changed() => return (close::ENDING, "Boite is closing.".into()),
        }
        if key.is_some_and(|key| !server.holder(key).is_ok_and(|holder| holder.is_some())) {
            return (close::DEVICE_REVOKED, "This device was removed.".into());
        }
        if !server.app.read(|view| group::way(view, &way.machine)).is_ok_and(|way| way.is_some()) {
            return (close::ENDING, "That machine left the group.".into());
        }
    }
}
