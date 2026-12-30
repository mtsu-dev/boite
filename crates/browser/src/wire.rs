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
    orders: UnboundedSender<String>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    asked: u64,
    waiting: HashMap<u64, oneshot::Sender<Result<Box<RawValue>>>>,
    /// Who hears the events of each session. That of the browser itself has no name.
    sessions: HashMap<String, Vec<UnboundedSender<Event>>>,
    closed: bool,
}

#[derive(Clone)]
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
    /// Gives its orders to `orders`. Whoever carries them says what is [heard](Self::hear) in return.
    pub fn new(orders: UnboundedSender<String>) -> Arc<Self> {
        Arc::new(Self { orders, state: Mutex::default() })
    }

    /// Speaks to a browser until its pipe closes.
    pub fn piped(
        mut to: impl AsyncWrite + Send + Unpin + 'static,
        from: impl AsyncRead + Send + Unpin + 'static,
    ) -> Arc<Self> {
        let (orders, mut ordered) = unbounded_channel::<String>();
        let wire = Self::new(orders);
        host::task::spawn(async move {
            while let Some(order) = ordered.recv().await {
                if to.write_all(&(order + "\0").into_bytes()).await.is_err() {
                    break;
                }
            }
        });
        let heard = wire.clone();
        host::task::spawn(async move {
            let (mut from, mut said) = (BufReader::with_capacity(256 << 10, from), vec![]);
            while from.read_until(0, &mut said).await.is_ok_and(|read| read > 0) {
                said.pop();
                heard.hear(&said);
                said.clear();
            }
            heard.close();
        });
        wire
    }

    /// Nothing is heard any more: whoever waits for an answer learns so, and so does whoever follows a session.
    pub fn close(&self) {
        let mut state = self.state.lock();
        state.closed = true;
        state.waiting.clear();
        state.sessions.clear();
    }

    pub fn hear(&self, said: &[u8]) {
        // A script of ours may cut the words of a page in the middle of a character.
        let said = api::json::mended(said);
        let Ok(said) = serde_json::from_str::<Said>(&said) else { return };
        let mut state = self.state.lock();
        if let Some(id) = said.id {
            let answer = match said.error {
                Some(fault) => Err(anyhow!(fault.message)),
                None => Ok(said.result.unwrap_or(RawValue::NULL).to_owned()),
            };
            state.waiting.remove(&id).map(|waiting| waiting.send(answer));
        } else if let (Some(name), Some(params)) = (said.method, said.params)
            && let Some((first, others)) =
                state.sessions.get(said.session_id.unwrap_or_default()).and_then(|heard| heard.split_first())
        {
            let event = Event { name: name.into(), params: params.to_owned() };
            others.iter().for_each(|other| drop(other.send(event.clone())));
            let _ = first.send(event);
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

    /// One of its sessions, and what happens there from now on, for each who asks.
    pub fn session(self: &Arc<Self>, id: &str) -> (Session, UnboundedReceiver<Event>) {
        let (events, heard) = unbounded_channel();
        let mut state = self.state.lock();
        if !state.closed {
            let hearers = state.sessions.entry(id.into()).or_default();
            hearers.retain(|hearer| !hearer.is_closed());
            hearers.push(events);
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

    /// The same, but it leaves now and not once somebody waits for it: for orders that have to come one after the other.
    pub fn order_now(&self, method: &'static str, params: Value) -> impl Future<Output = Result<()>> + use<> {
        let answer = timeout(PATIENCE, self.send(method, params));
        async move {
            let answer = answer.await.with_context(|| format!("the browser does not answer ({method})"))?;
            answer.context("the browser is gone")?.map(drop)
        }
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
            let _ = self.wire.orders.send(order.to_string());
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

    /// What the browser said, for one whose orders somebody else carries.
    pub fn hear(&self, said: &str) {
        self.wire.hear(said.as_bytes());
    }

    /// The browser is gone, with every session of it.
    pub fn close(&self) {
        self.wire.close();
    }

    /// Nothing is heard of it any more.
    pub fn forget(&self) {
        self.wire.state.lock().sessions.remove(&self.id);
    }
}
