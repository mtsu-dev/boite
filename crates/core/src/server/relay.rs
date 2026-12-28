//! A way to another machine of the group for a client that does not reach it: this machine does, and passes on what the
//! two say to each other.
//!
//! It reads the hello, which says who the client is here and who it is there, and understands nothing after it. It
//! takes a message only once the last one is gone, so whoever reads slowly makes the other side wait, and not this one
//! remember.

use super::{Body, Server, quiet::Quiet, reply, socket, strangers::Knock};
use crate::{
    Caller,
    artifacts::views,
    devices::Known,
    error::{Error, log},
    group,
    hub::Frame,
    tickets, web,
};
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
/// How often the other machine is asked for a sign of life, and how long its silence may last. That a machine went to
/// sleep shows sooner than that a phone did.
const PING_THERE: Duration = Duration::from_secs(10);
const SILENCE_THERE: Duration = Duration::from_secs(25);
/// How long one side may take to read a message, which it holds back the other for.
const SLOW: Duration = Duration::from_secs(10);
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
    if way.path == RPC || is_ticket(&way.path, browser::STREAM) {
        return socket::upgrade(server, request, from, door, Some(way));
    }
    if !is_ticket(&way.path, tickets::ROUTE) && !is_ticket(&way.path, views::ROUTE) {
        return not_found();
    }
    if ![Method::GET, Method::HEAD].contains(request.method()) {
        return reply(StatusCode::METHOD_NOT_ALLOWED, &json!({ "error": "This path has no such method." }));
    }
    match file(&way, &request).await {
        Ok(answer) => server.readable(request.headers(), answer),
        Err(_) => reply(StatusCode::BAD_GATEWAY, &json!({ "error": "that machine does not answer" })),
    }
}

/// Whether a path is that of a ticket, and leads nowhere else on the other machine.
fn is_ticket(path: &str, route: &str) -> bool {
    let ticket = path.strip_prefix(route).and_then(|rest| rest.split('?').next()).unwrap_or_default();
    (1..=256).contains(&ticket.len())
        && ticket.bytes().all(|letter| letter.is_ascii_alphanumeric() || b"_-".contains(&letter))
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
                let options = Options::default().with_limits(LARGEST, LARGEST);
                // A picture is as small as it gets. Words are not, and the machine may be behind a slow line.
                let options = match self.path == RPC {
                    true => options.with_balanced_compression(),
                    false => options.without_compression(),
                };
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
    let (known, hello) = match greet(server, &way, &mut from).await {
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
    let caller = known.as_ref().map_or(Caller::Core, |known| known.caller);
    server.app.hub.lock().passes(caller, true);
    group::presence(server.app, caller);
    let key = known.map(|known| known.key);
    let (code, reason) = carry(server, &way, key.as_deref(), hello, (&mut to, &mut from), is_sealed, door).await;
    end(&mut to, code, &reason).await;
    server.app.hub.lock().passes(caller, false);
    group::presence(server.app, caller);
    drop(ending);
}

/// Opens the way for a client that said who it is, and stays on it. Gives how that ended.
async fn carry(
    server: &'static Server,
    way: &Way,
    key: Option<&str>,
    hello: Option<(Value, Value)>,
    (to, from): (&mut Sender, &mut Receiver),
    is_sealed: bool,
    door: watch::Receiver<()>,
) -> (u16, String) {
    let Ok(far) = way.open(if is_sealed { "encrypted" } else { "plain" }).await else {
        if let Some((id, _)) = &hello {
            let away = Error::Unavailable("That machine does not answer.".into());
            tell(to, refusal(id, away)).await;
        }
        return (close::OVERLOADED, "That machine does not answer.".into());
    };
    let (mut far_to, far_from) = far.split();
    if let Some((_, hello)) = hello
        && far_to.send(WebFrame::text(hello.to_string())).await.is_err()
    {
        return (close::OVERLOADED, "That machine hung up.".into());
    }
    let ((here, from), (there, far_from)) = (Quiet::of(from), Quiet::of(far_from));
    let (code, reason) = tokio::select! {
        ended = pass(from, SILENCE, &mut far_to, (there, PING_THERE)) => ended,
        ended = pass(far_from, SILENCE_THERE, to, (here, PING)) => ended,
        ended = watch(server, way, key, door) => ended,
    };
    // Nobody asked for this end: a client only knows that its line was cut.
    if code == close::OVERLOADED {
        log!(Info, "group: the way to {} was cut: {reason}", way.machine);
    }
    // The one that ended it is not there to hear it any more.
    let _ = far_to.send(WebFrame::close(CloseCode::from(code), &*reason)).await;
    let _ = far_to.close().await;
    (code, reason)
}

/// Who the client is here, and its hello as the other machine is to hear it, with the
/// id of that. The pictures of a browser come on a connection without one.
async fn greet(
    server: &Server,
    way: &Way,
    from: &mut Receiver,
) -> Result<(Option<Known>, Option<(Value, Value)>), End> {
    if way.path != RPC {
        return Ok((None, None));
    }
    let unknown = || (close::UNAUTHORIZED, "The first message has to be a hello.".to_string(), None);
    let frame = timeout(HELLO, from.next()).await.ok().flatten().filter(|frame| frame.payload().len() <= LARGEST_HELLO);
    let mut hello: Value = frame.and_then(|frame| api::json::read(frame.payload()).ok()).ok_or_else(unknown)?;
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
    let why = if relay.is_null() { "which has no key" } else { "whose key opens nothing here" };
    here[proof] = relay;
    let known = api::from_value::<Hello>(&here).map_err(|error| Error::Invalid(format!("hello.relay: {error}")));
    match known.and_then(|here| server.whose(&here)) {
        Ok(known) if !matches!(known.caller, Caller::Agent(_) | Caller::Plugin(_)) => {
            Ok((Some(known), Some((id, hello))))
        }
        // It is this machine that has a proof for it, and not the other one that turned it away.
        Err(error) if error.problem().data.is_some() => refused(close::UNAUTHORIZED, error),
        _ => {
            // The other machine never hears of it.
            log!("group: refused to carry a client to {}, {why}", way.machine);
            refused(1008, Error::Refused("This machine passes on nothing for a client it does not know.".into()))
        }
    }
}

fn refusal(id: &Value, error: Error) -> Frame {
    let id = to_raw_value(id).expect("a value serialises");
    Frame::answer(&id, Err(&error))
}

/// Passes on what one side says, which is never silent for so long, and asks the other whether it is still there once
/// that one has been quiet for a while. Gives how that ended.
async fn pass(
    mut from: impl Stream<Item = WebFrame> + Unpin,
    silence: Duration,
    to: &mut (impl Sink<WebFrame> + Unpin),
    (quiet, long): (Quiet, Duration),
) -> (u16, String) {
    let mut silent_at = Instant::now() + silence;
    let away = |why: &str| (close::OVERLOADED, why.to_string());
    loop {
        let next = tokio::select! {
            biased;
            frame = from.next() => {
                let Some(frame) = frame else { return away("The other side is gone.") };
                silent_at = Instant::now() + silence;
                match frame.opcode() {
                    OpCode::Close => {
                        let code = frame.close_code().filter(|code| code.is_allowed()).map_or(1011, u16::from);
                        return (code, frame.close_reason().ok().flatten().unwrap_or_default().into());
                    }
                    OpCode::Ping | OpCode::Pong => continue,
                    _ => frame,
                }
            }
            () = quiet.lasts(long) => {
                quiet.starts_over();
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
