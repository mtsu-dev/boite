//! One connection of a client: its requests come in, their answers and the events go out.

use super::{Body, Server, answers::too_many, relay, reply, strangers::Knock, who::elsewhere};
use crate::{
    attachments,
    devices::Known,
    drafts,
    error::{Error, Result},
    group,
    hub::{Frame, Outgoing, Pace, To},
    logs::story::{self, Peer},
    origin,
    router::Caller,
    turns, words,
};
use api::{
    Audience::Members,
    PROTOCOL, Request as Call, close,
    core::{Hello, Named, Welcome},
    logs::Level,
    threads::Thread,
};
use futures_util::{
    FutureExt, SinkExt, StreamExt,
    stream::{SplitSink, SplitStream},
};
use hyper::{Request, Response, StatusCode, body::Incoming, header::ORIGIN};
use serde_json::{Value, json, value::RawValue};
use std::{net::IpAddr, ops::RangeInclusive, time::Duration};
use tokio::{
    sync::watch,
    time::{Instant, sleep_until, timeout},
};
use yawc::{Frame as WebFrame, HttpStream, OpCode, Options, WebSocket, close::CloseCode};

/// The largest message a client may send: a prompt with its images.
const LARGEST: usize = 16 << 20;
/// The same for a hello.
pub const LARGEST_HELLO: usize = 64 << 10;
/// How long the secret of a client may be that comes with a grant.
const NONCE: RangeInclusive<usize> = 16..=256;
/// How long a client has to say who it is.
pub const HELLO: Duration = Duration::from_secs(5);
/// How often a distant client is asked whether it still is there, and how long its silence may last.
pub const PING: Duration = Duration::from_secs(30);
pub const SILENCE: Duration = Duration::from_secs(75);

pub type Sender = SplitSink<WebSocket<HttpStream>, WebFrame>;
pub type Receiver = SplitStream<WebSocket<HttpStream>>;

/// `way` is for a client that this machine takes to another one.
pub fn upgrade(
    server: &'static Server,
    mut request: Request<Incoming>,
    from: IpAddr,
    door: watch::Receiver<()>,
    way: Option<relay::Way>,
) -> Response<Body> {
    let distant = elsewhere(request.headers(), from);
    let knock = distant.and_then(|from| server.strangers.knock(from));
    let near = distant.is_none();
    let is_plain = request.headers().get(relay::LINK).is_some_and(|link| link == "plain");
    let is_sealed = (near || server.is_sealed(request.headers(), from)) && !is_plain;
    if !server.trusts(request.headers()) {
        let origin =
            request.headers().get(ORIGIN).map(|origin| words::start(&String::from_utf8_lossy(origin.as_bytes()), 100));
        let message = format!("refused a websocket from origin {}", origin.as_deref().unwrap_or("(none)"));
        story::told(Level::Warn, "connections", "connection.origin-refused", message, Value::Null);
        return reply(StatusCode::FORBIDDEN, &json!({ "error": "forbidden origin" }));
    }
    if knock.is_none() && !near {
        let message = "refused a websocket: too many strangers wait at the door".into();
        story::told(Level::Warn, "connections", "connection.preauth-refused", message, Value::Null);
        return too_many();
    }
    let options = Options::default().with_limits(LARGEST, LARGEST);
    // Compressing costs more than sending when the other side is on this machine.
    let options = if near { options.without_compression() } else { options.with_balanced_compression() };
    let page = server.page(request.headers());
    match WebSocket::upgrade_with_options(&mut request, options) {
        Ok((response, socket)) => {
            tokio::spawn(async move {
                let Ok(socket) = socket.await else { return };
                let (to, from) = socket.split();
                if let Some(way) = way {
                    relay::converse(server, way, to, from, knock, is_sealed, door).await;
                } else {
                    // Even a phone that has no key yet says where it was served.
                    page.inspect(|page| group::served(server.app, page));
                    converse(server, to, from, knock, is_sealed, door).await;
                }
            });
            response.map(|_| Body::default())
        }
        Err(_) => reply(StatusCode::BAD_REQUEST, &json!({ "error": "This path is for WebSocket connections." })),
    }
}

/// `knock` is `None` for a client on this machine.
async fn converse(
    server: &'static Server,
    mut to: Sender,
    mut from: Receiver,
    knock: Option<Knock>,
    is_sealed: bool,
    mut door: watch::Receiver<()>,
) {
    let (near, began) = (knock.is_none(), Instant::now());
    let greeting = timeout(HELLO, from.next()).await.ok().flatten();
    let (id, Known { caller, key, token, device }, program, accepts) =
        match greeting.as_ref().map(|it| greet(server, it)) {
            Some(Ok(greeted)) => greeted,
            refused => {
                if let Some(knock) = &knock {
                    knock.refused().await;
                }
                let (code, answer) = refused.and_then(Result::err).unwrap_or((close::UNAUTHORIZED, None));
                let why = answer.as_ref().map(|(_, error)| error.problem().message);
                story::turned_away(&called(greeting.as_ref()), near, why.as_deref().unwrap_or("it said no hello"));
                if let Some((id, error)) = answer {
                    tell(&mut to, Frame::answer(&id, &Err::<(), _>(error))).await;
                }
                return end(&mut to, code, "The first message has to be a hello this core accepts.").await;
            }
        };
    drop(knock);
    let (client, outgoing, answer) = {
        let mut hub = server.app.hub.lock();
        let (client, outgoing) = hub.join(caller, key.clone(), is_sealed);
        hub.accepts(client, accepts);
        match &*program.name {
            "shell" => hub.is_desktop(client, near),
            "plugin" if caller == Caller::Owner => hub.is_plugin(client),
            _ => {}
        }
        if let Some(origin) = hub.origin(client) {
            *origin = origin::of(caller, &program, near);
        }
        (client, outgoing, hub.reserve(client))
    };
    // It could have been sent away between its hello and its place among the clients.
    if !server.holder(&key).is_ok_and(|holder| holder == Some(caller)) {
        server.app.hub.lock().leave(client);
        return end(&mut to, close::UNAUTHORIZED, "This client was sent away.").await;
    }
    if let Caller::Agent(own) = caller {
        let project = server.app.read(|view| Ok(view.get::<Thread>(own)?.project_id));
        project.ok().flatten().into_iter().for_each(|project| server.app.hub.lock().watch(client, Members(project)));
    }
    answer.fill(Frame::answer(&id, &Ok(Welcome { session: token, device, ..server.welcome(caller) })));
    group::presence(server.app, caller);
    let peer = Peer::new(client, caller, &program, near);
    peer.came();
    let ending = server.app.ending.subscribe();
    let mut sending = tokio::spawn(async move {
        send(to, outgoing, near).await;
        drop(ending);
    });
    let mut code = None;
    let left = loop {
        let frame = tokio::select! {
            frame = timeout(if near { Duration::MAX } else { SILENCE }, from.next()) => frame,
            _ = &mut sending => break "the core closed it",
            _ = door.changed() => break "the core stops",
        };
        let frame = match frame {
            // Whoever was sent away asks for nothing more, even if their connection still closes.
            Ok(Some(_)) if !server.app.hub.lock().knows(client) => break "the core sent it away",
            Ok(Some(frame)) => frame,
            Ok(None) => break "the client closed it",
            Err(_) => break "it was silent for too long",
        };
        if frame.opcode() != OpCode::Text {
            code = frame.close_code().map(u16::from).or(code);
            continue;
        }
        let refused = |id: &RawValue, error| {
            server.app.hub.lock().send(To::Client(client), Frame::answer(id, &Err::<(), _>(error)));
        };
        let asked = api::json::mended(frame.payload());
        match serde_json::from_str::<Call>(&asked) {
            // The same greeting again only asks whether anybody is there.
            Ok(Call { id: Some(id), method, .. }) if method == "hello" => {
                server.app.hub.lock().send(To::Client(client), Frame::answer(&id, &Ok(server.welcome(caller))));
            }
            Ok(call) => server.app.dispatch(caller, client, call),
            Err(error) => refused(RawValue::NULL, Error::Invalid(format!("This is not a request: {error}"))),
        }
    };
    peer.left(began.elapsed(), left, code);
    server.app.hub.lock().leave(client);
    turns::show(server.app, client, None, false);
    group::presence(server.app, caller);
    attachments::forget(server.app, client);
    drafts::forget(server.app, client);
    server.app.news.notify_one();
}

/// Why a client is not let in: the code its connection closes with, and what it is told before.
type Refusal = (u16, Option<(Box<RawValue>, Error)>);

/// What a program says it is called, whether or not it is let in.
fn called(greeting: Option<&WebFrame>) -> String {
    let said = greeting.filter(|frame| frame.payload().len() <= LARGEST_HELLO);
    let said = said.and_then(|frame| api::json::read::<Value>(frame.payload()).ok());
    said.and_then(|said| Some(said.pointer("/params/client/name")?.as_str()?.to_owned())).unwrap_or_default()
}

/// Who a client is, from the first thing it says. Also gives the id its answer carries, the name of its program, and the
/// newer events it understands.
/// One that is refused is told why before the connection closes: a device decides from it whether to try again.
fn greet(server: &Server, frame: &WebFrame) -> Result<(Box<RawValue>, Known, Named, Vec<String>), Refusal> {
    let unknown = (close::UNAUTHORIZED, None);
    let hello = Some(frame.payload()).filter(|hello| hello.len() <= LARGEST_HELLO).map(api::json::mended);
    let call = hello.as_deref().and_then(|hello| serde_json::from_str::<Call>(hello).ok());
    let Some(Call { id: Some(id), method, params, .. }) = call else { return Err(unknown) };
    let refused = |code, error| Err((code, Some((id.clone(), error))));
    if method != "hello" {
        return refused(close::UNAUTHORIZED, Error::Unauthorized("the first frame must be hello".into()));
    }
    let params = params.map_or("null", RawValue::get);
    if let Some(problem) = bad_nonce(params) {
        let data = json!({ "field": "nonce", "min": NONCE.start(), "max": NONCE.end() });
        return refused(close::UNAUTHORIZED, Error::Wrong(problem, data));
    }
    let hello = match serde_json::from_str::<Hello>(params) {
        Ok(hello) => hello,
        Err(error) => return refused(close::UNAUTHORIZED, Error::Invalid(format!("hello: {error}"))),
    };
    let is_apart = hello.protocol_version != PROTOCOL;
    let apart = || {
        let apart = Error::Invalid(format!("protocolVersion must be {PROTOCOL}"));
        refused(close::PROTOCOL_MISMATCH, apart)
    };
    // What is good once is not spent on a client that cannot stay.
    if is_apart && hello.token.is_none() {
        return apart();
    }
    match server.whose(&hello) {
        Ok(_) if is_apart => apart(),
        Ok(known) => Ok((id.clone(), known, hello.client, hello.accepts)),
        Err(error) => refused(close::UNAUTHORIZED, error),
    }
}

/// Why the secret that a client comes with is none. It would believe that it can ask again, and could not.
fn bad_nonce(params: &str) -> Option<String> {
    let params = serde_json::from_str::<Value>(params).ok()?;
    let (min, max) = (NONCE.start(), NONCE.end());
    match params.get("nonce")? {
        _ if params["token"].is_string() && !params["grant"].is_string() => {
            Some("nonce goes with a grant; a hello with a token takes none".into())
        }
        Value::String(nonce) if NONCE.contains(&nonce.encode_utf16().count()) => None,
        Value::String(nonce) => {
            Some(format!("nonce must be {min} to {max} characters, got {}", nonce.encode_utf16().count()))
        }
        other => {
            let kind = match other {
                Value::Null => "null",
                Value::Bool(_) => "boolean",
                Value::Number(_) => "number",
                _ => "object",
            };
            Some(format!("nonce must be a string of {min} to {max} characters, got {kind}"))
        }
    }
}

/// Sends what the hub has for a client: all that is ready at once, then a flush.
async fn send(mut to: Sender, mut outgoing: Outgoing, near: bool) {
    let mut ping_at = Instant::now() + PING;
    let mut pace = Pace::new(near);
    loop {
        let mut ready = tokio::select! {
            frame = outgoing.next() => frame.map_or_else(Vec::new, |frame| pace.take(frame)),
            () = pace.over() => pace.rest(),
            () = sleep_until(ping_at), if !near => {
                ping_at = Instant::now() + PING;
                if to.send(WebFrame::ping("boite")).await.is_err() {
                    return;
                }
                continue;
            }
        };
        loop {
            for bytes in ready.into_iter().flat_map(Frame::sent) {
                if to.feed(WebFrame::text(bytes)).await.is_err() {
                    return;
                }
            }
            let Some(frame) = outgoing.next().now_or_never().flatten() else { break };
            ready = pace.take(frame);
        }
        if to.flush().await.is_err() {
            return;
        }
        if outgoing.is_behind() {
            return end(&mut to, close::OVERLOADED, "This client is too slow to follow. It can connect again.").await;
        }
        if outgoing.is_closed() {
            for frame in pace.rest() {
                tell(&mut to, frame).await;
            }
            let (code, reason) = outgoing.end;
            return end(&mut to, code, reason).await;
        }
    }
}

/// Says one thing to a client that is about to be left.
pub async fn tell(to: &mut Sender, frame: Frame) {
    for bytes in frame.sent() {
        let _ = to.send(WebFrame::text(bytes)).await;
    }
}

pub async fn end(to: &mut Sender, code: u16, reason: &str) {
    let _ = to.send(WebFrame::close(CloseCode::from(code), reason)).await;
    let _ = to.close().await;
}
