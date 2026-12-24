//! This machine calls a contact, and calls again each time it is cut off, for as long as they are contacts.

use super::{
    Known, ask, find,
    hello::{self, Call},
    invite, is_carried, is_on, lan, link,
    public::{self, Place},
};
use crate::{
    App,
    error::{Error, log},
    policy, web,
};
use api::{contacts::Role, policy::Rule};
use parking_lot::Mutex;
use std::{
    net::SocketAddr,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll, ready},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    time::{Instant, timeout},
};
use yawc::{Options, WebSocket};

const LIMIT: Duration = Duration::from_secs(8);
/// How long to wait after the first failure, and after the first refusal. Each one more doubles it.
const FIRST: Duration = Duration::from_millis(25);
const REFUSED: Duration = Duration::from_millis(500);
const LONGEST: Duration = Duration::from_secs(60);
/// A link that was cut is called again at once, but no more often than this: some accept every call and drop it.
const AT_ONCE: Duration = Duration::from_secs(5);
/// How much of an answer is remembered.
const HEARD: usize = 8 << 10;

/// Why a call made no link.
enum Failed {
    /// What answered said no.
    Refused,
    /// It did for the date alone, and said the time there.
    Late,
    Away,
}

/// Calls until there is nobody to call any more.
pub async fn keep(app: &'static App, id: String) {
    let (mut wait, mut last_cut, mut last_late) = (Duration::ZERO, None::<Instant>, None::<Instant>);
    let recently = |last: &mut Option<Instant>| {
        let is_recent = last.is_some_and(|last| last.elapsed() < AT_ONCE);
        if !is_recent {
            *last = Some(Instant::now());
        }
        is_recent
    };
    loop {
        let again = app.contacts.peers.lock().entry(id.clone()).or_default().again.clone();
        let Some(known) = to_call(app, &id) else {
            if let Some(peer) = app.contacts.peers.lock().get_mut(&id) {
                peer.is_called = false;
            }
            // It may have come back between the two.
            return if to_call(app, &id).is_some() {
                link::settle(app)
            };
        };
        let called = tokio::select! {
            called = call(app, &known, Call::Link) => called,
            () = again.notified() => {
                wait = Duration::ZERO;
                continue;
            }
        };
        let first = match called {
            Ok(socket) => {
                let since = Instant::now();
                link::stay(app, &id, socket, Role::Guest, None).await;
                if since.elapsed() >= AT_ONCE {
                    wait = Duration::ZERO;
                }
                if !recently(&mut last_cut) {
                    continue;
                }
                FIRST
            }
            Err(Failed::Late) if !recently(&mut last_late) => continue,
            Err(Failed::Refused) => REFUSED,
            Err(Failed::Late | Failed::Away) => FIRST,
        };
        wait = (wait * 2).clamp(first, LONGEST);
        if timeout(wait, again.notified()).await.is_ok() {
            wait = Duration::ZERO;
        }
    }
}

fn to_call(app: &'static App, id: &str) -> Option<Known> {
    let known = app.read(|view| Ok(find(view, id)?.filter(|_| is_on(view))));
    known.ok().flatten().filter(|known| known.role == Role::Guest && known.url.is_some() && is_carried(known))
}

/// Whether the machine that is known by its key answers there.
pub async fn probe(app: &'static App, known: &Known, how: Call) -> Result<(), &'static str> {
    let called = match call(app, known, how).await {
        Err(Failed::Late) => call(app, known, how).await,
        called => called,
    };
    match called {
        Ok(_) => Ok(()),
        Err(Failed::Refused | Failed::Late) => Err("it says no"),
        Err(Failed::Away) => Err("nobody with its key is there"),
    }
}

async fn call(app: &'static App, known: &Known, how: Call) -> Result<WebSocket<Overheard>, Failed> {
    let (request, hello) = hello::say(app, known, how).map_err(|_| Failed::Away)?;
    let heard = Arc::new(Mutex::new(vec![]));
    let dial = async {
        let url = known.url.as_deref().unwrap_or_default();
        let stream = web::connect(&url.parse()?, place(app, known).await?).await?;
        let stream = Overheard { stream, heard: heard.clone() };
        let options = Options::default().with_limits(link::LARGEST, link::LARGEST).without_compression();
        let to = format!("{}{}", url.replacen("http", "ws", 1), link::ROUTE).parse()?;
        anyhow::Ok(WebSocket::handshake_with_request(to, stream, options, request).await?)
    };
    let error = match timeout(LIMIT, dial).await.map_err(anyhow::Error::from).flatten() {
        Ok(socket) if how == Call::Link => return Ok(socket),
        Ok(mut socket) => {
            let proof = timeout(LIMIT, link::proof(&mut socket)).await.ok().flatten();
            let is_it = proof.is_some_and(|proof| hello::proves(known, &hello, &proof));
            return if is_it { Ok(socket) } else { Err(Failed::Away) };
        }
        Err(error) => error,
    };
    let heard = String::from_utf8_lossy(&heard.lock()).into_owned();
    let head = heard.split("\r\n\r\n").next().unwrap_or_default();
    if !head.starts_with("HTTP/1.1 403") {
        log!(Info, "contacts: {} does not answer: {error:#}", known.name);
        return Err(Failed::Away);
    }
    let there = hello::time_there(known, &hello, head);
    if there.is_some_and(|now| ask::learn(app, &known.core_id, now)) {
        log!("contacts: the clock of {} is not that of this machine: it is called by its own", known.name);
        return Err(Failed::Late);
    }
    Err(Failed::Refused)
}

/// Where to call a contact, if its name does not lead there yet. It may have left the tailnet since it was written
/// down, and this machine the network that both were in.
pub async fn place(app: &App, known: &Known) -> anyhow::Result<Option<SocketAddr>> {
    let url = known.url.as_deref().unwrap_or_default();
    if known.lan {
        policy::check(Rule::NetworkLan).map_err(Error::into_anyhow)?;
    }
    if known.lan && lan::is_local(url) {
        lan::check(url, "contact.url").map_err(Error::into_anyhow)?;
        return Ok(None);
    }
    invite::check_name(url, "contact.url").await.map_err(Error::into_anyhow)?;
    Ok(if let Place::At(at) = public::place(app, &url.parse()?).await { Some(at) } else { None })
}

/// A stream whose first words are remembered: a refusal says in them what the WebSocket library leaves out.
struct Overheard {
    stream: web::Stream,
    heard: Arc<Mutex<Vec<u8>>>,
}

impl AsyncRead for Overheard {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, into: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let before = into.filled().len();
        ready!(Pin::new(&mut self.stream).poll_read(cx, into))?;
        let mut heard = self.heard.lock();
        let room = HEARD - heard.len();
        heard.extend(into.filled()[before..].iter().take(room));
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Overheard {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, bytes: &[u8]) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, bytes)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}
