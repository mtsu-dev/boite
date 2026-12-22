//! One connection of a client: its requests come in, their answers and the events go out.

use super::{Body, Known, Server, reply};
use crate::{
    attachments,
    error::{Error, Result, log},
    hub::{Frame, Outgoing, To},
};
use api::{PROTOCOL, Request as Call, close, core::Hello};
use futures_util::{
    FutureExt, SinkExt, StreamExt,
    stream::{SplitSink, SplitStream},
};
use hyper::{Request, Response, StatusCode, body::Incoming};
use serde_json::{json, value::RawValue};
use std::time::Duration;
use tokio::time::{Instant, sleep_until, timeout};
use yawc::{Frame as WebFrame, HttpStream, OpCode, Options, WebSocket, close::CloseCode};

/// The largest message a client may send: a prompt with its images.
const LARGEST: usize = 16 << 20;
/// How long a client has to say who it is.
const HELLO: Duration = Duration::from_secs(5);
/// How often a distant client is asked whether it still is there, and how long its silence may last.
const PING: Duration = Duration::from_secs(30);
const SILENCE: Duration = Duration::from_secs(75);

type Sender = SplitSink<WebSocket<HttpStream>, WebFrame>;
type Receiver = SplitStream<WebSocket<HttpStream>>;

pub fn upgrade(server: &'static Server, mut request: Request<Incoming>, near: bool) -> Response<Body> {
    let options = Options::default().with_limits(LARGEST, LARGEST);
    // Compressing costs more than sending when the other side is on this machine.
    let options = if near { options.without_compression() } else { options.with_low_latency_compression() };
    let trusted = server.trusts(request.headers());
    match WebSocket::upgrade_with_options(&mut request, options) {
        Ok((response, socket)) => {
            tokio::spawn(async move {
                let Ok(socket) = socket.await else { return };
                let (mut to, from) = socket.split();
                if !trusted {
                    end(&mut to, close::BAD_ORIGIN, "This page is not Boite's.").await;
                } else {
                    converse(server, to, from, near).await;
                }
            });
            response.map(|_| Body::default())
        }
        Err(_) => reply(StatusCode::BAD_REQUEST, &json!({ "error": "This path is for WebSocket connections." })),
    }
}

async fn converse(server: &'static Server, mut to: Sender, mut from: Receiver, near: bool) {
    let greeting = timeout(HELLO, from.next()).await.ok().flatten();
    let (id, Known { caller, key, .. }, program) = match greeting.map(|frame| greet(server, &frame)) {
        Some(Ok(greeted)) => greeted,
        Some(Err((code, reason))) => return end(&mut to, code, reason).await,
        None => return end(&mut to, close::UNAUTHORIZED, "The first message has to be hello.").await,
    };
    let (client, outgoing) = {
        let mut hub = server.app.hub.lock();
        let (client, outgoing) = hub.join(caller, key);
        if program == "shell" {
            hub.is_desktop(client, near);
        }
        hub.send(To::Client(client), Frame::answer(&id, &Ok(server.welcome(caller))));
        (client, outgoing)
    };
    let ending = server.ending.subscribe();
    let mut sending = tokio::spawn(async move {
        send(to, outgoing, near).await;
        drop(ending);
    });
    loop {
        let frame = tokio::select! {
            frame = timeout(if near { Duration::MAX } else { SILENCE }, from.next()) => frame.ok().flatten(),
            _ = &mut sending => None,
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
    attachments::forget(server.app, client);
}

/// Who a client is, from the first thing it says. Also gives the id its answer carries, and the name of its program.
fn greet(server: &Server, frame: &WebFrame) -> Result<(Box<RawValue>, Known, String), (u16, &'static str)> {
    let unknown = (close::UNAUTHORIZED, "The first message has to be hello.");
    let call = serde_json::from_slice::<Call>(frame.payload()).map_err(|_| unknown)?;
    let (Some(id), "hello", Some(params)) = (call.id, &*call.method, call.params) else { return Err(unknown) };
    let hello = serde_json::from_str::<Hello>(params.get()).map_err(|_| unknown)?;
    if hello.protocol_version != PROTOCOL {
        return Err((close::PROTOCOL_MISMATCH, "This client and this core are too far apart. Update the older one."));
    }
    let known = hello.token.and_then(|token| {
        server.whose(&token).unwrap_or_else(|error| {
            log!("hello: {error:?}");
            None
        })
    });
    Ok((id, known.ok_or((close::UNAUTHORIZED, "This token is not one of this core."))?, hello.client.name))
}

/// Sends what the hub has for a client: all that is ready at once, then a flush.
async fn send(mut to: Sender, mut outgoing: Outgoing, near: bool) {
    let mut ping_at = Instant::now() + PING;
    loop {
        let mut next = tokio::select! {
            frame = outgoing.next() => frame.map(text),
            () = sleep_until(ping_at), if !near => {
                ping_at = Instant::now() + PING;
                Some(WebFrame::ping("boite"))
            }
        };
        while let Some(frame) = next {
            if to.feed(frame).await.is_err() {
                return;
            }
            next = match outgoing.next().now_or_never() {
                Some(frame) => frame.map(text),
                None => break,
            };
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

fn text(frame: Frame) -> WebFrame {
    WebFrame::text(frame.bytes())
}

async fn end(to: &mut Sender, code: u16, reason: &str) {
    let _ = to.send(WebFrame::close(CloseCode::from(code), reason)).await;
    let _ = to.close().await;
}
