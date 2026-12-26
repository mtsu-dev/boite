//! The way to a Dexter server: a WebSocket, and what it means when that ends.
//!
//! Derived from Dexter by Steelman Labs (<https://github.com/Steelman-Labs/dexter>, commit 959f53a5), licensed under
//! the Apache License, Version 2.0; see THIRD_PARTY_NOTICES.md. Modified for Boite.

use super::{
    Named, SETTINGS,
    wire::{Heard, Say, read},
};
use crate::web;
use anyhow::{Context, Result, bail};
use futures_util::{SinkExt as _, StreamExt as _, stream::SplitStream};
use host::task::Task;
use hyper::{Request, header::AUTHORIZATION};
use std::time::Duration;
use tokio::{sync::mpsc, time::timeout};
use yawc::{Frame, OpCode, Options, WebSocket, WebSocketError, close::CloseCode};

/// The largest message of a server, whose rows are few.
const LARGEST: usize = 8 << 20;
/// How many pictures wait for a slow way. Those that come after are not sent: the model needs what is there now.
const WAITING: usize = 64;
const CONNECTS: Duration = Duration::from_secs(10);
/// How long the server has to hear a goodbye.
const GOODBYE: Duration = Duration::from_secs(2);

pub struct Link {
    /// What this side calls the session, the only one it hears of.
    pub session: String,
    out: mpsc::Sender<Vec<u8>>,
    from: SplitStream<WebSocket<web::Stream>>,
    writes: Task<()>,
}

impl Link {
    pub async fn open(url: &str, key: Option<&str>, session: String) -> Result<Self> {
        let open = async {
            let stream = web::connect(&url.replacen("ws", "http", 1).parse()?, None).await?;
            let options = Options::default().with_limits(LARGEST, LARGEST).without_compression();
            let mut request = Request::builder();
            if let Some(key) = key {
                request = request.header(AUTHORIZATION, format!("Bearer {key}"));
            }
            anyhow::Ok(WebSocket::handshake_with_request(url.parse()?, stream, options, request).await?)
        };
        let socket = match timeout(CONNECTS, open).await {
            Ok(Ok(socket)) => socket,
            Ok(Err(error)) => {
                if let Some(WebSocketError::InvalidStatusCode(401 | 403)) = error.downcast_ref() {
                    let why =
                        format!("the Dexter server refused the key (HTTP 401 or 403); the owner sets it in {SETTINGS}");
                    return Err(Named("key", why).into());
                }
                return Err(unreachable(&format!("{error:#}")));
            }
            Err(_) => {
                let why = format!("the Dexter server did not answer within {} s", CONNECTS.as_secs());
                return Err(Named("dexterPointerUrl", why).into());
            }
        };
        let (mut to, from) = socket.split();
        let (out, mut said) = mpsc::channel::<Vec<u8>>(WAITING);
        let writes = host::task::spawn(async move {
            while let Some(message) = said.recv().await {
                if to.send(Frame::binary(message)).await.is_err() {
                    return;
                }
            }
            let _ = to.send(Frame::close(CloseCode::from(1000), "closed by the client")).await;
        });
        Ok(Self { session, out, from, writes })
    }

    pub async fn say(&self, what: &Say<'_>) -> Result<()> {
        // The other end says why it went.
        let _ = self.out.send(rmp_serde::to_vec_named(what)?).await;
        Ok(())
    }

    /// Whether there was room for it.
    pub fn try_say(&self, what: &Say<'_>) -> Result<bool> {
        Ok(self.out.try_send(rmp_serde::to_vec_named(what)?).is_ok())
    }

    pub async fn hear(&mut self) -> Result<Heard> {
        loop {
            let Some(frame) = self.from.next().await else { return Err(gone(1006, "")) };
            match frame.opcode() {
                OpCode::Close => {
                    let code = frame.close_code().map_or(1005, u16::from);
                    return Err(gone(code, frame.close_reason().ok().flatten().unwrap_or_default()));
                }
                OpCode::Text => bail!("the server sent a text frame; the protocol is binary"),
                OpCode::Binary => {
                    let heard = read(frame.payload(), &self.session).context("the server sent a bad message")?;
                    if let Some(heard) = heard {
                        return Ok(heard);
                    }
                }
                _ => {}
            }
        }
    }

    /// What `wanted` makes of the answer, which has to come within a time.
    pub async fn expect<T>(
        &mut self,
        what: &str,
        limit: Duration,
        wanted: impl FnOnce(Heard) -> Result<T, Heard>,
    ) -> Result<T> {
        let heard = timeout(limit, self.hear()).await;
        let heard =
            heard.with_context(|| format!("no {what} from the Dexter server within {} s", limit.as_secs()))??;
        wanted(heard).map_err(|other| anyhow::anyhow!("expected {what} from the Dexter server, got {}", other.name()))
    }

    /// Says goodbye, and waits a moment for the other side to hear it.
    pub async fn close(mut self) {
        let end = async {
            if self.say(&Say::SessionEnd { session_id: &self.session }).await.is_ok() {
                while !matches!(self.hear().await, Ok(Heard::Ended) | Err(_)) {}
            }
        };
        let _ = timeout(GOODBYE, end).await;
        drop(self.out);
        let _ = timeout(GOODBYE, self.writes).await;
    }
}

fn unreachable(why: &str) -> anyhow::Error {
    let why = format!(
        "could not connect to the Dexter server ({why}): check the address and the key in {SETTINGS}, and that the \
         server runs and its firewall lets this machine in"
    );
    Named("dexterPointerUrl", why).into()
}

/// Why the server hung up, by its code.
fn gone(code: u16, reason: &str) -> anyhow::Error {
    let reason = if reason.is_empty() { String::new() } else { format!(": {reason}") };
    let why = match code {
        4401 => {
            let why = format!("the Dexter server refused the key{reason}; the owner sets it in {SETTINGS}");
            return Named("key", why).into();
        }
        1008 => format!("the Dexter server is busy with another client{reason}"),
        4400 => format!("the Dexter server refused the session{reason}"),
        4410 => format!("the Dexter server ended the session{reason}"),
        1002 | 1006 => return unreachable(&format!("close code {code}{reason}")),
        _ => format!("the connection to the Dexter server closed (close code {code}{reason})"),
    };
    anyhow::anyhow!(why)
}
