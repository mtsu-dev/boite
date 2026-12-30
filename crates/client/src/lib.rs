//! A client of the core: what the command line, the app and the tests speak through.
//!
//! ```ignore
//! let (client, welcome, mut events) = Client::connect(url, token, "app").await?;
//! let thread = client.call::<threads::Get>(params).await?;
//! while let Some(event) = events.next().await {}
//! ```

/// The core goes to the servers of others the same way.
#[cfg(any(target_os = "android", all(test, not(target_arch = "wasm32"))))]
#[path = "../../core/src/web/first.rs"]
mod first;
pub mod folder;
pub mod pictures;
#[cfg(target_arch = "wasm32")]
mod socket;
#[cfg(any(target_os = "android", all(test, not(target_arch = "wasm32"))))]
pub mod way;

#[cfg(not(target_arch = "wasm32"))]
use anyhow::Context;
use anyhow::Result;
use api::{
    Event, Incoming, Method, PROTOCOL, Problem, Request, code,
    core::{Greet, Hello, Named, Welcome},
};
#[cfg(not(target_arch = "wasm32"))]
use futures_util::{SinkExt, StreamExt};
use parking_lot::Mutex;
use serde::{
    Serialize,
    de::{DeserializeOwned, Error as _},
};
use serde_json::{
    Value,
    value::{RawValue, to_raw_value},
};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
};
#[cfg(not(target_arch = "wasm32"))]
use tokio::io::{AsyncRead, AsyncWrite};
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
#[cfg(not(target_arch = "wasm32"))]
use yawc::{Frame, OpCode, Options, WebSocket};

/// The largest message the core may send: a conversation with everything in it.
#[cfg(not(target_arch = "wasm32"))]
const LARGEST: usize = 64 << 20;

/// A connection. Its clones share it, and it closes when the last one is gone.
#[derive(Clone)]
pub struct Client {
    /// `None` is the end.
    frames: mpsc::UnboundedSender<Option<String>>,
    waiting: Arc<Waiting>,
}

#[derive(Default)]
struct Waiting {
    asked: AtomicU64,
    /// Who waits for which answer, `None` once the connection is over.
    calls: Mutex<Option<HashMap<u64, Asker>>>,
}

/// What a connection does with each thing the core says. Its end is that of the connection: nobody waits any more.
struct Hears {
    waiting: Arc<Waiting>,
    tell: mpsc::UnboundedSender<Told>,
}

/// Where an answer goes.
enum Asker {
    Call(oneshot::Sender<Incoming>),
    /// Among the events.
    Post,
}

/// What the core tells, in order. Ends with the connection.
pub struct Events(mpsc::UnboundedReceiver<Told>);

#[derive(Debug)]
pub struct Told {
    pub name: String,
    /// The [`Client::post`] this answers, for what is not an event.
    pub answers: Option<u64>,
    payload: Result<Box<RawValue>, Problem>,
}

impl Client {
    /// Opens a connection to the core at `url`, such as `http://127.0.0.1:7337`.
    pub async fn connect(url: &str, token: &str, name: &str) -> Result<(Self, Welcome, Events)> {
        let named = Named { name: name.into(), version: env!("CARGO_PKG_VERSION").into(), device: None };
        let token = Some(token.into());
        Self::open(
            url,
            &Hello {
                token,
                grant: None,
                nonce: None,
                device: None,
                ticket: None,
                protocol_version: PROTOCOL,
                client: named,
                accepts: vec![],
            },
        )
        .await
    }

    /// The same for whoever has something else to show than a token. A core that says no answers with a [`Problem`].
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    pub async fn open(url: &str, hello: &Hello) -> Result<(Self, Welcome, Events)> {
        let host = url
            .trim_end_matches('/')
            .strip_prefix("http://")
            .with_context(|| format!("{url} is not an http address"))?;
        let stream = TcpStream::connect(host).await.with_context(|| format!("no core answers at {url}"))?;
        stream.set_nodelay(true)?;
        Self::over(stream, url, hello).await
    }

    /// The same on a phone, encrypted or not. A core that passes on what a client says takes more than a [`Hello`].
    #[cfg(target_os = "android")]
    pub async fn open(url: &str, hello: &impl Serialize) -> Result<(Self, Welcome, Events)> {
        let stream = way::open(url).await.with_context(|| format!("no core answers at {url}"))?;
        Self::over(stream, url, hello).await
    }

    /// The same in a page, whose browser opens the way, encrypted or not. A core that passes on what a client says takes
    /// more than a [`Hello`].
    #[cfg(target_arch = "wasm32")]
    pub async fn open(url: &str, hello: &impl Serialize) -> Result<(Self, Welcome, Events)> {
        let mut socket = socket::Socket::open(&format!("{}/rpc", url.trim_end_matches('/'))).await?;
        let (client, mut sent, hears, events) = Self::new();
        wasm_bindgen_futures::spawn_local(async move {
            loop {
                tokio::select! {
                    frame = sent.recv() => match frame.flatten() {
                        Some(frame) if socket.say(&frame).is_ok() => {}
                        _ => return,
                    },
                    said = socket.next() => match said {
                        Some(socket::Said::Text(text)) => hears.hear(text.as_bytes()),
                        Some(socket::Said::Bytes(_)) => {}
                        None => return,
                    },
                }
            }
        });
        client.greet(hello, events).await
    }

    /// The same on a way that is already open, such as an encrypted one. A core that passes on what a client says takes
    /// more than a [`Hello`].
    #[cfg(not(target_arch = "wasm32"))]
    #[expect(clippy::disallowed_methods, reason = "it knows nothing of the host, and starts two")]
    pub async fn over<S>(stream: S, url: &str, hello: &impl Serialize) -> Result<(Self, Welcome, Events)>
    where
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        let host = url.trim_end_matches('/').split_once("://").map_or(url, |(_, host)| host);
        let options = Options::default().with_limits(LARGEST, LARGEST).without_compression();
        let socket = WebSocket::handshake(format!("ws://{host}/rpc").parse()?, stream, options).await?;

        let (mut to, mut from) = socket.split();
        let (client, mut sent, hears, events) = Self::new();
        tokio::spawn(async move {
            while let Some(Some(frame)) = sent.recv().await {
                if to.send(Frame::text(frame)).await.is_err() {
                    return;
                }
            }
            let _ = to.close().await;
        });
        tokio::spawn(async move {
            while let Some(frame) = from.next().await {
                if frame.opcode() == OpCode::Text {
                    hears.hear(frame.payload());
                }
            }
        });
        client.greet(hello, events).await
    }

    /// One whose way is open: what it has to say, and who is to hear what the core does.
    fn new() -> (Self, mpsc::UnboundedReceiver<Option<String>>, Hears, Events) {
        let (frames, sent) = mpsc::unbounded_channel();
        let (tell, told) = mpsc::unbounded_channel();
        let waiting = Arc::new(Waiting { calls: Mutex::new(Some(HashMap::new())), ..Waiting::default() });
        (Self { frames, waiting: waiting.clone() }, sent, Hears { waiting, tell }, Events(told))
    }

    async fn greet(self, hello: &impl Serialize, events: Events) -> Result<(Self, Welcome, Events)> {
        let welcome = read::<Greet>(self.answer(Greet::NAME, to_raw_value(hello)).await)?;
        Ok((self, welcome, events))
    }

    /// Asks the core for something. The connection may close first: that is a [`Problem`] of its own.
    pub async fn call<M: Method>(&self, params: &M::Params) -> Result<M::Answer, Problem> {
        read::<M>(self.answer(M::NAME, to_raw_value(params)).await)
    }

    /// The same by the name of a method, for a caller that reads only a part of the answer.
    pub async fn raw(&self, method: &str, params: &Value) -> Result<Value, Problem> {
        let answer = self.answer(method, to_raw_value(params)).await?;
        serde_json::from_str(answer.get()).map_err(|error| strange(method, &error))
    }

    /// What is the same for every method, so that a program holds it once.
    async fn answer(&self, method: &str, params: serde_json::Result<Box<RawValue>>) -> Result<Box<RawValue>, Problem> {
        let (answer, answered) = oneshot::channel();
        self.send(method, params, Asker::Call(answer))?;
        let Incoming { result, error, .. } = answered.await.map_err(|_| gone())?;
        error.map_or(Ok(result.unwrap_or_default()), Err)
    }

    /// Asks without waiting: the answer comes among the events, after what it already tells and before what it does
    /// not. A client that keeps a copy of a conversation needs that order.
    pub fn post<M: Method>(&self, params: &M::Params) -> Result<u64, Problem> {
        self.send(M::NAME, to_raw_value(params), Asker::Post)
    }

    /// Whether something was asked that is not answered yet.
    pub fn awaits(&self) -> bool {
        self.waiting.calls.lock().as_ref().is_some_and(|calls| !calls.is_empty())
    }

    /// Says goodbye, for a program about to end: a core takes a connection that only stops for one that broke.
    pub async fn close(&self) {
        let _ = self.frames.send(None);
        self.frames.closed().await;
    }

    fn send(&self, method: &str, params: serde_json::Result<Box<RawValue>>, asker: Asker) -> Result<u64, Problem> {
        let strange = |error| strange(method, &error);
        let id = self.waiting.asked.fetch_add(1, Relaxed);
        let params = params.map_err(strange)?;
        let id_sent = Some(to_raw_value(&id).map_err(strange)?);
        let request = Request { id: id_sent, method: method.into(), params: Some(&params), progress: false };
        let request = serde_json::to_string(&request).map_err(strange)?;
        self.waiting.calls.lock().as_mut().ok_or_else(gone)?.insert(id, asker);
        self.frames.send(Some(request)).map_err(|_| gone())?;
        Ok(id)
    }
}

fn gone() -> Problem {
    Problem { code: code::UNAVAILABLE, message: "The connection to Boite is closed.".into(), data: None }
}

fn strange(method: &str, error: &serde_json::Error) -> Problem {
    Problem { code: code::INTERNAL, message: format!("{method}: {error}"), data: None }
}

fn read<M: Method>(answer: Result<Box<RawValue>, Problem>) -> Result<M::Answer, Problem> {
    serde_json::from_str(answer?.get()).map_err(|error| strange(M::NAME, &error))
}

impl Hears {
    fn hear(&self, frame: &[u8]) {
        let Ok(frame) = api::json::read::<Incoming>(frame) else { return };
        if let Some(name) = frame.method {
            let _ = self.tell.send(Told { name, answers: None, payload: Ok(frame.params.unwrap_or_default()) });
        } else if let Some(id) = frame.id.as_ref().and_then(Value::as_u64)
            && let Some(asker) = self.waiting.calls.lock().as_mut().and_then(|calls| calls.remove(&id))
        {
            match asker {
                Asker::Call(answer) => drop(answer.send(frame)),
                Asker::Post => {
                    let payload = frame.error.map_or(Ok(frame.result.unwrap_or_default()), Err);
                    let _ = self.tell.send(Told { name: String::new(), answers: Some(id), payload });
                }
            }
        }
    }
}

impl Drop for Hears {
    fn drop(&mut self) {
        self.waiting.calls.lock().take();
    }
}

impl Events {
    pub async fn next(&mut self) -> Option<Told> {
        self.0.recv().await
    }

    /// What has already come, without waiting.
    pub fn try_next(&mut self) -> Option<Told> {
        self.0.try_recv().ok()
    }
}

impl Told {
    pub fn is<E: Event>(&self) -> bool {
        self.name == E::NAME
    }

    /// The event, when it is this one: another may have all of its fields.
    pub fn read<E: Event + DeserializeOwned>(&self) -> serde_json::Result<E> {
        if !self.is::<E>() {
            return Err(serde_json::Error::custom(format!("{} is not {}", self.name, E::NAME)));
        }
        serde_json::from_str(self.text())
    }

    /// The payload as it came.
    pub fn text(&self) -> &str {
        self.payload.as_ref().map_or("null", |payload| payload.get())
    }

    /// What the core answered, for the [`Client::post`] of that method.
    pub fn answer<M: Method>(self) -> Result<M::Answer, Problem> {
        read::<M>(self.payload)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{RunId, ThreadId, talk, windows, workflows};

    /// The panel that shows a window took any event of its conversation for the end of it.
    #[test]
    fn an_event_is_never_read_as_another() {
        let ran = workflows::Changed { thread_id: ThreadId::new(), run_id: RunId::new() };
        let payload = Ok(to_raw_value(&ran).unwrap());
        let told = Told { name: workflows::Changed::NAME.into(), answers: None, payload };
        assert_eq!(told.read::<workflows::Changed>().unwrap().run_id, ran.run_id);
        assert!(told.read::<talk::Changed>().is_err(), "it has all of its fields");
        assert!(told.read::<windows::Changed>().is_err(), "it lacks one that may be missing");
    }
}
