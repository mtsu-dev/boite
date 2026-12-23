//! One connection of a client: its requests come in, their answers and the events go out.

use super::{Body, Server, relay, reply, strangers::Knock, too_many};
use crate::{
    attachments,
    devices::Known,
    drafts,
    error::{Error, Result},
    group,
    hub::{Frame, Outgoing, To},
    origin, turns,
};
use api::{
    PROTOCOL, Request as Call, close,
    core::{Hello, Named, Welcome},
};
use futures_util::{
    FutureExt, SinkExt, StreamExt,
    stream::{SplitSink, SplitStream},
};
use hyper::{Request, Response, StatusCode, body::Incoming};
use serde_json::{json, value::RawValue};
use std::{net::IpAddr, time::Duration};
use tokio::{
    sync::watch,
    time::{Instant, sleep_until, timeout},
};
use yawc::{Frame as WebFrame, HttpStream, OpCode, Options, WebSocket, close::CloseCode};

/// The largest message a client may send: a prompt with its images.
const LARGEST: usize = 16 << 20;
/// The same for a hello.
pub const LARGEST_HELLO: usize = 64 << 10;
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
    let distant = server.origin(request.headers(), from);
    let knock = distant.and_then(|from| server.strangers.knock(from));
    let near = distant.is_none();
    let is_plain = request.headers().get(relay::LINK).is_some_and(|link| link == "plain");
    let is_sealed = (near || server.is_sealed(request.headers(), from)) && !is_plain;
    if knock.is_none() && !near {
        return too_many();
    }
    let options = Options::default().with_limits(LARGEST, LARGEST);
    // Compressing costs more than sending when the other side is on this machine.
    let options = if near { options.without_compression() } else { options.with_low_latency_compression() };
    let trusted = server.trusts(request.headers());
    let page = server.page(request.headers());
    match WebSocket::upgrade_with_options(&mut request, options) {
        Ok((response, socket)) => {
            tokio::spawn(async move {
                let Ok(socket) = socket.await else { return };
                let (mut to, from) = socket.split();
                if !trusted {
                    end(&mut to, close::BAD_ORIGIN, "This page is not Boite's.").await;
                } else if let Some(way) = way {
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
    let near = knock.is_none();
    let greeting = timeout(HELLO, from.next()).await.ok().flatten();
    let (id, Known { caller, key, token, device }, program, accepts) = match greeting.map(|frame| greet(server, &frame))
    {
        Some(Ok(greeted)) => greeted,
        refused => {
            if let Some(knock) = &knock {
                knock.refused().await;
            }
            let (code, answer) = refused.and_then(Result::err).unwrap_or((close::UNAUTHORIZED, None));
            if let Some(answer) = answer {
                tell(&mut to, answer).await;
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
            "plugin" if caller == crate::Caller::Owner => hub.is_plugin(client),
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
    answer.fill(Frame::answer(&id, &Ok(Welcome { session: token, device, ..server.welcome(caller) })));
    group::presence(server.app, caller);
    let ending = server.app.ending.subscribe();
    let mut sending = tokio::spawn(async move {
        send(to, outgoing, near).await;
        drop(ending);
    });
    loop {
        let frame = tokio::select! {
            frame = timeout(if near { Duration::MAX } else { SILENCE }, from.next()) => frame.ok().flatten(),
            _ = &mut sending => None,
            _ = door.changed() => None,
        };
        // Whoever was sent away asks for nothing more, even if their connection still closes.
        let Some(frame) = frame.filter(|_| server.app.hub.lock().knows(client)) else { break };
        if frame.opcode() != OpCode::Text {
            continue;
        }
        let refused = |id: &RawValue, error| {
            server.app.hub.lock().send(To::Client(client), Frame::answer(id, &Err::<(), _>(error)));
        };
        match serde_json::from_slice::<Call>(frame.payload()) {
            // The same greeting again only asks whether anybody is there.
            Ok(Call { id: Some(id), method, .. }) if method == "hello" => {
                server.app.hub.lock().send(To::Client(client), Frame::answer(&id, &Ok(server.welcome(caller))));
            }
            Ok(call) => server.app.dispatch(caller, client, call),
            Err(error) => refused(RawValue::NULL, Error::Invalid(format!("This is not a request: {error}"))),
        }
    }
    server.app.hub.lock().leave(client);
    turns::show(server.app, client, None, false);
    group::presence(server.app, caller);
    attachments::forget(server.app, client);
    drafts::forget(server.app, client);
    server.app.news.notify_one();
}

/// Why a client is not let in: the code its connection closes with, and what it is told before.
type Refusal = (u16, Option<Frame>);

/// Who a client is, from the first thing it says. Also gives the id its answer carries, the name of its program, and the
/// newer events it understands.
/// One that is refused is told why before the connection closes: a device decides from it whether to try again.
fn greet(server: &Server, frame: &WebFrame) -> Result<(Box<RawValue>, Known, Named, Vec<String>), Refusal> {
    let unknown = (close::UNAUTHORIZED, None);
    let hello = Some(frame.payload()).filter(|hello| hello.len() <= LARGEST_HELLO);
    let call = hello.and_then(|hello| serde_json::from_slice::<Call>(hello).ok());
    let Some(Call { id: Some(id), params, .. }) = call.filter(|call| call.method == "hello") else {
        return Err(unknown);
    };
    let refused = |code, error| Err((code, Some(Frame::answer(&id, &Err::<(), _>(error)))));
    let hello = match serde_json::from_str::<Hello>(params.map_or("null", RawValue::get)) {
        Ok(hello) => hello,
        Err(error) => return refused(close::UNAUTHORIZED, Error::Invalid(format!("hello: {error}"))),
    };
    if hello.protocol_version != PROTOCOL {
        let apart = Error::Invalid("This client and this core are too far apart. Update the older one.".into());
        return refused(close::PROTOCOL_MISMATCH, apart);
    }
    match server.whose(&hello) {
        Ok(known) => Ok((id, known, hello.client, hello.accepts)),
        Err(error) => refused(close::UNAUTHORIZED, error),
    }
}

/// Sends what the hub has for a client: all that is ready at once, then a flush.
async fn send(mut to: Sender, mut outgoing: Outgoing, near: bool) {
    let mut ping_at = Instant::now() + PING;
    loop {
        let mut next = tokio::select! {
            frame = outgoing.next() => frame,
            () = sleep_until(ping_at), if !near => {
                ping_at = Instant::now() + PING;
                if to.send(WebFrame::ping("boite")).await.is_err() {
                    return;
                }
                continue;
            }
        };
        while let Some(frame) = next {
            for bytes in frame.sent() {
                if to.feed(WebFrame::text(bytes)).await.is_err() {
                    return;
                }
            }
            next = outgoing.next().now_or_never().flatten();
        }
        if to.flush().await.is_err() {
            return;
        }
        if outgoing.is_behind() {
            return end(&mut to, close::OVERLOADED, "This client is too slow to follow. It can connect again.").await;
        }
        if outgoing.is_closed() {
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
