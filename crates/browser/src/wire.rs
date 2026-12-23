//! The DevTools protocol, over the pipe of a browser: orders out, answers and events in, one JSON text each and a zero
//! after it. A tab, and a frame that has a process of its own, is a session of that one pipe.

use anyhow::{Context, Result, anyhow};
use parking_lot::Mutex;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json, value::RawValue};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    sync::{
        mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
        oneshot,
    },
    time::{Instant, sleep, timeout},
};

/// Longer than a browser at work takes to answer anything that does not wait for its page.
pub const PATIENCE: Duration = Duration::from_secs(30);
const PASSES: Duration = Duration::from_millis(10);
const PASSES_WITHIN: Duration = Duration::from_secs(5);

pub struct Wire {
    orders: UnboundedSender<Vec<u8>>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    asked: u64,
    waiting: HashMap<u64, oneshot::Sender<Result<Box<RawValue>>>>,
    /// Who hears the events of each session. That of the browser itself has no name.
    sessions: HashMap<String, UnboundedSender<Event>>,
    closed: bool,
}

pub struct Event {
    pub name: String,
    params: Box<RawValue>,
}

impl Event {
    pub fn read<'a, T: Deserialize<'a>>(&'a self) -> Result<T> {
        serde_json::from_str(self.params.get()).with_context(|| self.name.clone())
    }
}

/// What the browser says: an event, or the answer to the order of that number.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Said<'a> {
    id: Option<u64>,
    session_id: Option<&'a str>,
    method: Option<&'a str>,
    #[serde(borrow)]
    params: Option<&'a RawValue>,
    #[serde(borrow)]
    result: Option<&'a RawValue>,
    error: Option<Fault>,
}

#[derive(Deserialize)]
struct Fault {
    message: String,
}

impl Wire {
    /// Speaks to a browser until its pipe closes, which also closes the channel of every session.
    pub fn new(
        mut to: impl AsyncWrite + Send + Unpin + 'static,
        from: impl AsyncRead + Send + Unpin + 'static,
    ) -> Arc<Self> {
        let (orders, mut ordered) = unbounded_channel::<Vec<u8>>();
        let wire = Arc::new(Self { orders, state: Mutex::default() });
        tokio::spawn(async move {
            while let Some(order) = ordered.recv().await {
                if to.write_all(&order).await.is_err() {
                    break;
                }
            }
        });
        let heard = wire.clone();
        tokio::spawn(async move {
            let (mut from, mut said) = (BufReader::with_capacity(256 << 10, from), vec![]);
            while from.read_until(0, &mut said).await.is_ok_and(|read| read > 0) {
                said.pop();
                heard.hear(&said);
                said.clear();
            }
            let mut state = heard.state.lock();
            state.closed = true;
            state.waiting.clear();
            state.sessions.clear();
        });
        wire
    }

    fn hear(&self, said: &[u8]) {
        let Ok(said) = serde_json::from_slice::<Said>(said) else { return };
        let mut state = self.state.lock();
        if let Some(id) = said.id {
            let answer = match said.error {
                Some(fault) => Err(anyhow!(fault.message)),
                None => Ok(said.result.unwrap_or(RawValue::NULL).to_owned()),
            };
            state.waiting.remove(&id).map(|waiting| waiting.send(answer));
        } else if let (Some(name), Some(params)) = (said.method, said.params)
            && let Some(session) = state.sessions.get(said.session_id.unwrap_or_default())
        {
            let _ = session.send(Event { name: name.into(), params: params.to_owned() });
            // Whoever listens to a session learns so that it is over.
            if name == "Target.detachedFromTarget" {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct Detached {
                    session_id: String,
                }
                if let Ok(Detached { session_id }) = serde_json::from_str(params.get()) {
                    state.sessions.remove(&session_id);
                }
            }
        }
    }

    /// One of its sessions, and what happens there from now on.
    pub fn session(self: &Arc<Self>, id: &str) -> (Session, UnboundedReceiver<Event>) {
        let (events, heard) = unbounded_channel();
        let mut state = self.state.lock();
        if !state.closed {
            state.sessions.insert(id.into(), events);
        }
        (Session { wire: self.clone(), id: id.into() }, heard)
    }
}

#[derive(Clone)]
pub struct Session {
    wire: Arc<Wire>,
    pub id: String,
}

impl Session {
    pub async fn ask<T: DeserializeOwned>(&self, method: &str, params: Value) -> Result<T> {
        let answer = timeout(PATIENCE, self.wait(method, params)).await;
        answer.with_context(|| format!("the browser does not answer ({method})"))?
    }

    /// The same, for an answer that comes when something happens.
    pub async fn wait<T: DeserializeOwned>(&self, method: &str, params: Value) -> Result<T> {
        let answer = self.send(method, params).await.context("the browser is gone")??;
        serde_json::from_str(answer.get()).with_context(|| format!("the browser answered {method} in another way"))
    }

    /// The same, for an order of which only the failure says something.
    pub async fn order(&self, method: &str, params: Value) -> Result<()> {
        self.ask::<Value>(method, params).await.map(drop)
    }

    /// The same, for an order that the browser refuses while a page passes from one process to another.
    pub async fn insist(&self, method: &str, params: Value) -> Result<()> {
        let end = Instant::now() + PASSES_WITHIN;
        loop {
            match self.order(method, params.clone()).await {
                // No event says when it is over.
                Err(error) if error.to_string().contains("Not attached to an active page") && Instant::now() < end => {
                    sleep(PASSES).await;
                }
                done => return done,
            }
        }
    }

    /// Gives an order now. Dropping what this returns leaves its answer unread.
    pub fn send(&self, method: &str, params: Value) -> oneshot::Receiver<Result<Box<RawValue>>> {
        let (answer, answered) = oneshot::channel();
        let mut state = self.wire.state.lock();
        if !state.closed {
            state.asked += 1;
            let mut order = json!({ "id": state.asked, "method": method, "params": params });
            if !self.id.is_empty() {
                order["sessionId"] = self.id.as_str().into();
            }
            let id = state.asked;
            state.waiting.insert(id, answer);
            // Under the lock, so that orders leave in the order of their numbers.
            let _ = self.wire.orders.send((order.to_string() + "\0").into_bytes());
        }
        answered
    }

    /// Another session of the same browser.
    pub fn sibling(&self, id: &str) -> (Self, UnboundedReceiver<Event>) {
        self.wire.session(id)
    }

    pub fn is(&self, other: &Self) -> bool {
        self.id == other.id
    }

    /// Nothing is heard of it any more.
    pub fn forget(&self) {
        self.wire.state.lock().sessions.remove(&self.id);
    }
}
