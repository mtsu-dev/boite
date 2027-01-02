//! One connection of a client: its requests come in, their answers and the events go out.

use super::{
    Body, Server,
    answers::too_many,
    pieces::{self, Came, Pieces, Road},
    quiet::Quiet,
    relay, reply,
    strangers::Knock,
    who::elsewhere,
};
use crate::{
    attachments,
    devices::Known,
    drafts,
    error::{Error, Result},
    group,
    hub::{ClientId, Frame, Outgoing, Pace, To},
    logs::story::{self, Peer},
    origin,
    router::Caller,
    turns, words,
};
use api::{
    Audience::Members,
    LARGEST, PACED, PROTOCOL, Request as Call, close,
    core::{Hello, Named, Overheard, Welcome},
    logs::Level,
    threads::Thread,
};
use bytes::Bytes;
use futures_util::{
    FutureExt, SinkExt, Stream, StreamExt,
    stream::{Peekable, SplitSink, SplitStream},
};
use hyper::{Request, Response, StatusCode, body::Incoming, header::ORIGIN};
use serde_json::{Value, json, value::RawValue};
use std::{future, net::IpAddr, ops::RangeInclusive, pin::Pin, time::Duration};
use tokio::{
    sync::watch,
    time::{Instant, sleep_until, timeout},
};
use yawc::{Frame as WebFrame, HttpStream, OpCode, Options, WebSocket, close::CloseCode};

/// The largest first message a client may send.
const LARGEST_HELLO: usize = 64 << 10;
/// How long the secret of a client may be that comes with a grant.
const NONCE: RangeInclusive<usize> = 16..=256;
/// How long a client has to say who it is.
pub const HELLO: Duration = Duration::from_secs(5);
/// After how much silence a distant client is asked whether it still is there, and how long it may last. A page at rest
/// asks by itself before that, every 48 seconds, and some proxies hang up after a minute without a word.
pub const PING: Duration = Duration::from_secs(55);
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
    let overheard = server.overheard(request.headers(), from, near);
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
            host::task::spawn(async move {
                let Ok(socket) = socket.await else { return };
                let (to, from) = socket.split();
                if let Some(way) = way {
                    relay::converse(server, way, to, from, knock, overheard, door).await;
                } else {
                    // Even a phone that has no key yet says where it was served.
                    page.inspect(|page| group::served(server.app, page));
                    converse(server, to, Quiet::of(from), knock, overheard, door).await;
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
    (quiet, from): (Quiet, impl Stream<Item = WebFrame> + Unpin),
    knock: Option<Knock>,
    overheard: Overheard,
    mut door: watch::Receiver<()>,
) {
    let (near, began) = (knock.is_none(), Instant::now());
    let (mut from, mut news) = (from.peekable(), group::changes(server.app));
    let greeting = timeout(HELLO, from.next()).await.ok().flatten();
    let mut greeted = greeting.as_ref().map(|it| greet(server, it));
    // A device goes to every machine of its group as soon as one lets it in, and can be faster than the news of it.
    // Turned away, it would try again a minute later. It holds the door no longer than one that says nothing.
    while let Some(Err((_, Some((_, Error::Unheard))))) = &greeted {
        let told = tokio::select! {
            told = news.changed() => told.is_ok(),
            () = sleep_until(began + HELLO) => false,
            () = hung_up(&mut from) => false,
            _ = door.changed() => false,
        };
        if !told {
            break;
        }
        greeted = greeting.as_ref().map(|it| greet(server, it));
    }
    let (id, Known { caller, key, token, device }, program, accepts) = match greeted {
        Some(Ok(greeted)) => greeted,
        refused => {
            if let Some(knock) = &knock {
                knock.refused().await;
            }
            let (code, answer) = refused.and_then(Result::err).unwrap_or((close::UNAUTHORIZED, None));
            let why = answer.as_ref().map(|(_, error)| error.problem().message);
            story::turned_away(&called(greeting.as_ref()), near, why.as_deref().unwrap_or("it said no hello"));
            if let Some((id, error)) = answer {
                tell(&mut to, Frame::answer(&id, Err(&error))).await;
            }
            return end(&mut to, code, "The first message has to be a hello this core accepts.").await;
        }
    };
    drop(knock);
    let (heard, road) = watch::channel(0);
    let road = accepts.iter().any(|name| name == PACED).then(|| Road::new(road));
    let (client, outgoing, answer) = {
        let mut hub = server.app.hub.lock();
        let (client, outgoing) = hub.join(caller, key.clone(), overheard);
        hub.accepts(client, accepts);
        match &*program.name {
            "shell" => hub.is_desktop(client, near),
            "plugin" => hub.is_plugin(client),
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
    answer.fill(Frame::answer(
        &id,
        Ok(&Welcome { session: token, device, link: Some(overheard), ..server.welcome(caller) }),
    ));
    group::presence(server.app, caller);
    let peer = Peer::new(client, caller, &program, near);
    peer.came();
    let ending = server.app.ending.subscribe();
    let mut sending = host::task::spawn(async move {
        send(to, outgoing, near, quiet, road).await;
        drop(ending);
    });
    let (mut code, mut pieces) = (None, Pieces::default());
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
            code = frame.close_code().filter(|_| frame.opcode() == OpCode::Close).map(u16::from).or(code);
            continue;
        }
        let said = match pieces.take(frame.into_payload()) {
            Came::Whole(said) => said,
            Came::Piece(bit, whole) => {
                server.app.hub.lock().send(To::Client(client), Frame::taken(&bit));
                let Some(whole) = whole else { continue };
                whole
            }
            Came::Heard => {
                heard.send_modify(|count| *count += 1);
                continue;
            }
            Came::TooMuch => {
                server.app.hub.lock().end(client, close::TOO_MUCH, pieces::LIMIT);
                break "it sent more than it may at once";
            }
        };
        ask(server, caller, client, &said);
    };
    peer.left(began.elapsed(), left, code);
    server.app.hub.lock().leave(client);
    turns::show(server.app, client, None, false);
    group::presence(server.app, caller);
    attachments::forget(server.app, client);
    drafts::forget(server.app, client);
    server.app.news.notify_one();
}

/// Until a client is gone. What it says meanwhile is left for whoever reads it next.
async fn hung_up(from: &mut Peekable<impl Stream<Item = WebFrame> + Unpin>) {
    if Pin::new(from).peek().await.is_some_and(|frame| frame.opcode() != OpCode::Close) {
        future::pending().await
    }
}

fn ask(server: &'static Server, caller: Caller, client: ClientId, said: &[u8]) {
    let answer = |frame| {
        server.app.hub.lock().send(To::Client(client), frame);
    };
    match serde_json::from_str::<Call>(&api::json::mended(said)) {
        // The same greeting again only asks whether anybody is there.
        Ok(Call { id: Some(id), method, .. }) if method == "hello" => {
            answer(Frame::answer(&id, Ok(&server.welcome(caller))));
        }
        Ok(call) => server.app.dispatch(caller, client, call),
        Err(error) => {
            let error = Error::Invalid(format!("This is not a request: {error}"));
            answer(Frame::answer(RawValue::NULL, Err(&error)));
        }
    }
}

/// Why a client is not let in: the code its connection closes with, and what it is told before.
type Refusal = (u16, Option<(Box<RawValue>, Error)>);

/// What a program says it is called, whether or not it is let in.
fn called(greeting: Option<&WebFrame>) -> String {
    let said = greeting.filter(|frame| frame.payload().len() <= LARGEST_HELLO);
    let said = said.and_then(|frame| api::json::read::<Value>(frame.payload()).ok());
    said.and_then(|said| Some(said.pointer("/params/client/name")?.as_str()?.to_owned())).unwrap_or_default()
}

/// Whether a first message can be one: a text, as all that comes after it, and a short one.
pub fn is_hello(frame: &WebFrame) -> bool {
    frame.opcode() == OpCode::Text && frame.payload().len() <= LARGEST_HELLO
}

/// Who a client is, from the first thing it says. Also gives the id its answer carries, the name of its program, and the
/// newer events it understands.
/// One that is refused is told why before the connection closes: a device decides from it whether to try again.
fn greet(server: &Server, frame: &WebFrame) -> Result<(Box<RawValue>, Known, Named, Vec<String>), Refusal> {
    let unknown = (close::UNAUTHORIZED, None);
    let hello = Some(frame).filter(|frame| is_hello(frame)).map(|frame| api::json::mended(frame.payload()));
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

/// Sends what the hub has for a client: all that is ready at once, then a flush. A long answer that nothing hangs on
/// leaves when there is nothing else, a piece at a time, so that a click never waits for a file.
/// Through a `road` only as many leave as it takes.
async fn send(mut to: Sender, mut outgoing: Outgoing, near: bool, quiet: Quiet, mut road: Option<Road>) {
    let mut pace = Pace::new(near);
    loop {
        let has_room = road.as_ref().is_none_or(Road::has_room);
        let mut ready = tokio::select! {
            biased;
            () = quiet.lasts(PING), if !near => {
                quiet.starts_over();
                if to.send(WebFrame::ping("boite")).await.is_err() {
                    return;
                }
                continue;
            }
            frame = outgoing.next() => frame.map_or_else(Vec::new, |frame| pace.take(frame)),
            () = pace.over() => pace.rest(),
            () = heard(&mut road) => continue,
            () = future::ready(()), if has_room && outgoing.keeps() => vec![],
        };
        loop {
            for frame in ready {
                if frame.gives_way() {
                    outgoing.keep(frame, road.is_some());
                } else if feed(&mut to, frame.sent()).await.is_err() {
                    return;
                }
            }
            let Some(frame) = outgoing.next().now_or_never().flatten() else { break };
            ready = pace.take(frame);
        }
        let piece = if has_room { outgoing.piece() } else { None };
        if let (Some(road), Some(_)) = (&mut road, &piece) {
            road.takes(Instant::now());
        }
        if feed(&mut to, piece).await.is_err() || to.flush().await.is_err() {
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

/// Until the client has another of the pieces that are on their way.
async fn heard(road: &mut Option<Road>) {
    match road {
        Some(road) => road.news().await,
        None => future::pending().await,
    }
}

async fn feed(to: &mut Sender, all: impl IntoIterator<Item = Bytes>) -> yawc::Result<()> {
    for bytes in all {
        to.feed(WebFrame::text(bytes)).await?;
    }
    Ok(())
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
