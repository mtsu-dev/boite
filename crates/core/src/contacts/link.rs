//! The way between two contacts that the one who calls keeps open. Both ask over it, and it stays for as long as either
//! hears from the other.

use super::{
    DOCUMENT, Peer,
    ask::{self, LIMIT, Said},
    call, changed, is_carried, is_on, list, mirror, own,
    state::NAMED,
    tell,
};
use crate::{
    App,
    error::{Error, Result, log},
    group::seal::SEALED,
    token,
};
use api::contacts::{Role, Updated};
use futures_util::{SinkExt, StreamExt};
use hyper::StatusCode;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, future::pending, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::{mpsc, oneshot, watch},
    time::{Instant, interval_at, sleep, timeout},
};
use yawc::{Frame as WebFrame, OpCode, WebSocket, close::CloseCode};

pub const ROUTE: &str = "/coordination/contact/link";
/// The largest message: an answer in its envelope.
pub const LARGEST: usize = 8 << 20;
/// How often whoever calls asks for a sign of life, and how long the silence of each side may last.
const PING: Duration = Duration::from_secs(10);
const SILENCE: Duration = Duration::from_secs(25);
/// How long the other side may take to read a message, and to hear a goodbye.
const SLOW: Duration = Duration::from_secs(30);
const GOODBYE: Duration = Duration::from_secs(1);
/// How long whoever calls waits to hear that the link carries its own questions. Without it they go to the address.
const CAPS: Duration = Duration::from_millis(25);

/// An open link.
pub struct Way {
    /// Told from the one before it, which may still be closing.
    number: u64,
    out: mpsc::UnboundedSender<Out>,
    /// The other side answers questions here.
    carries: bool,
    waiting: HashMap<String, oneshot::Sender<Said>>,
}

enum Out {
    Say(Frame),
    End(u16, &'static str),
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
enum Frame {
    /// The first that whoever is called says: the link carries the questions of both.
    Caps {
        duplex: u8,
    },
    Req {
        id: String,
        body: String,
        signature: String,
    },
    Res {
        id: String,
        status: u16,
        body: String,
        signature: String,
    },
    Proof {
        signature: String,
    },
}

impl Peer {
    fn end(&self, code: u16, why: &'static str) {
        if let Some(way) = &self.link {
            let _ = way.out.send(Out::End(code, why));
        }
    }
}

/// Makes the links be as the contacts are: who is to be called is, and who is gone hears it.
pub fn settle(app: &'static App) {
    if app.contacts.is_up.get().is_none() {
        return;
    }
    let mut known = app.read(|view| Ok(if is_on(view) { list(view)? } else { vec![] })).unwrap_or_default();
    known.retain(is_carried);
    let mut to_call = vec![];
    {
        let mut peers = app.contacts.peers.lock();
        for (id, peer) in &*peers {
            if !peer.leaves && !known.iter().any(|known| known.core_id == *id) {
                peer.end(1000, "contact removed");
            }
        }
        for known in known.iter().filter(|known| known.role == Role::Guest && known.url.is_some()) {
            let peer = peers.entry(known.core_id.clone()).or_default();
            if !std::mem::replace(&mut peer.is_called, true) {
                to_call.push(known.core_id.clone());
            }
        }
    }
    for id in to_call {
        host::task::spawn(call::keep(app, id));
    }
}

/// The way to a contact changed: it is called again at once.
pub fn call_again(app: &App, id: &str) {
    if let Some(peer) = app.contacts.peers.lock().get(id) {
        peer.end(1000, "replaced by a newer link");
        peer.again.notify_one();
    }
}

/// Everybody is called at once, however long they were to wait.
pub fn call_all(app: &App) {
    app.contacts.peers.lock().values().for_each(|peer| peer.again.notify_one());
}

/// A contact is gone, and what was known of it.
pub fn close(app: &App, id: &str) {
    if let Some(peer) = app.contacts.peers.lock().get_mut(id) {
        peer.end(1000, "contact removed");
        peer.again.notify_one();
        // Whoever calls it lives until it sees that. It may be a contact again by then.
        let (link, is_called) = (peer.link.take(), peer.is_called);
        *peer = Peer { link, is_called, again: peer.again.clone(), news: peer.news.clone(), ..Peer::default() };
    }
}

/// Asks over the link, if there is one that carries it. `None` when no answer came.
pub async fn carry(app: &App, id: &str, body: &[u8]) -> Option<Said> {
    let (named, body) = (token::new(), String::from_utf8(body.to_vec()).ok()?);
    let (answer, answered) = oneshot::channel();
    {
        let mut peers = app.contacts.peers.lock();
        let way = peers.get_mut(id)?.link.as_mut().filter(|way| way.carries)?;
        way.waiting.insert(named.clone(), answer);
        way.out.send(Out::Say(Frame::Req { id: named.clone(), body, signature: SEALED.into() })).ok()?;
    }
    let said = timeout(LIMIT, answered).await;
    if said.is_err()
        && let Some(way) = app.contacts.peers.lock().get_mut(id).and_then(|peer| peer.link.as_mut())
    {
        way.waiting.remove(&named);
    }
    said.ok()?.ok()
}

/// Says that this machine holds the key that was asked about, to one that wanted nothing else.
pub async fn prove<S: AsyncRead + AsyncWrite + Send + Unpin>(mut socket: WebSocket<S>, signature: String) {
    let proof = serde_json::to_string(&Frame::Proof { signature }).expect("a frame serialises");
    let _ = timeout(SLOW, async {
        socket.send(WebFrame::text(proof)).await.ok()?;
        while socket.next().await.is_some_and(|frame| frame.opcode() != OpCode::Close) {}
        Some(())
    })
    .await;
}

/// What whoever is called signed of the hello, if it says that first.
pub async fn proof<S: AsyncRead + AsyncWrite + Send + Unpin>(socket: &mut WebSocket<S>) -> Option<String> {
    match serde_json::from_slice(socket.next().await?.payload()).ok()? {
        Frame::Proof { signature } => Some(signature),
        _ => None,
    }
}

/// Keeps a link until one of the two has enough. `side` is what this machine is on it, and `door` what it came through.
pub async fn stay<S: AsyncRead + AsyncWrite + Send + Unpin>(
    app: &'static App,
    id: &str,
    socket: WebSocket<S>,
    side: Role,
    door: Option<watch::Receiver<()>>,
) {
    let (out, mut queue) = mpsc::unbounded_channel();
    let is_caller = side == Role::Guest;
    let Ok(number) = open(app, id, out.clone(), !is_caller) else { return };
    let mut ending = app.ending.subscribe();
    let (mut to, mut from) = socket.split();
    let write = async {
        let mut ping = interval_at(Instant::now() + PING, PING);
        loop {
            let next = tokio::select! {
                next = queue.recv() => next,
                _ = ping.tick(), if is_caller => None,
            };
            let frame = match next {
                Some(Out::Say(frame)) => WebFrame::text(serde_json::to_string(&frame).expect("a frame serialises")),
                Some(Out::End(code, why)) => {
                    let goodbye = async { to.send(WebFrame::close(CloseCode::from(code), why)).await.map(drop) };
                    let _ = timeout(GOODBYE, goodbye).await;
                    let _ = timeout(GOODBYE, to.close()).await;
                    return;
                }
                None => WebFrame::ping("boite"),
            };
            if !timeout(SLOW, to.send(frame)).await.is_ok_and(|sent| sent.is_ok()) {
                return;
            }
        }
    };
    let read = async {
        // One that never asks for a sign of life is an old one, which says nothing while it has nothing to say.
        let mut patience = is_caller.then_some(SILENCE);
        loop {
            let frame = match patience {
                Some(patience) => timeout(patience, from.next()).await.ok().flatten(),
                None => from.next().await,
            };
            let Some(frame) = frame else { return };
            match frame.opcode() {
                OpCode::Text => heard(app, id, number, &out, frame.payload()),
                OpCode::Ping if !is_caller => patience = Some(SILENCE * 2),
                OpCode::Close => return,
                _ => {}
            }
        }
    };
    let told = async {
        if is_caller {
            let news = app.contacts.peers.lock().entry(id.into()).or_default().news.clone();
            let _ = timeout(CAPS, news.notified()).await;
        }
        tell::follow(app, id).await;
    };
    let shut = async {
        match door {
            Some(mut door) => tokio::select! {
                _ = ending.changed() => {}
                _ = door.changed() => {}
            },
            None => drop(ending.changed().await),
        }
        let _ = out.send(Out::End(1001, "core stopping"));
        pending::<()>().await;
    };
    tokio::select! {
        () = write => {}
        () = read => {}
        () = told => {}
        () = named(app), if !is_caller => {}
        () = shut => {}
    }
    closed(app, id, number);
}

/// Nothing tells when this machine gets another name, which whoever calls it has to hear of. It never ends by itself.
async fn named(app: &'static App) {
    loop {
        own(app).await;
        sleep(NAMED).await;
    }
}

/// It takes the place of the one before.
fn open(app: &'static App, id: &str, out: mpsc::UnboundedSender<Out>, carries: bool) -> Result<u64> {
    static NUMBER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let number = NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    app.write(|tx| {
        let mut list = if is_on(tx) { list(tx)? } else { vec![] };
        let Some(known) = list.iter_mut().find(|known| known.core_id == id) else {
            return Err(Error::Refused("not a contact".into()));
        };
        known.last_seen_at = Some(tx.now);
        // What this side said last may have been lost with the last link.
        known.sync_pending += 1;
        tx.put_document(DOCUMENT, &list)?;
        if carries {
            let _ = out.send(Out::Say(Frame::Caps { duplex: 1 }));
        }
        let mut peers = tx.app.contacts.peers.lock();
        let peer = peers.entry(id.into()).or_default();
        peer.end(1000, "replaced by a newer link");
        peer.link = Some(Way { number, out, carries, waiting: HashMap::new() });
        changed(tx);
        Ok(number)
    })
}

fn closed(app: &'static App, id: &str, number: u64) {
    {
        let mut peers = app.contacts.peers.lock();
        let Some(peer) = peers.get_mut(id) else { return };
        if peer.link.take_if(|way| way.number == number).is_none() {
            return;
        }
    }
    app.hub.lock().emit(&Updated {});
    mirror::settle(app);
}

/// Something that the other side said on its link.
fn heard(app: &'static App, id: &str, number: u64, out: &mpsc::UnboundedSender<Out>, text: &[u8]) {
    // What a later version says besides is for later versions.
    let Ok(frame) = serde_json::from_slice(text) else { return };
    match frame {
        Frame::Req { id: named, body, signature } => {
            let (id, out) = (id.to_string(), out.clone());
            host::task::spawn(async move {
                let Said { status, body, is_sealed } =
                    ask::answer(app, &id, signature == SEALED, body.as_bytes()).await;
                let body = String::from_utf8(body).unwrap_or_default();
                let signature = if is_sealed { SEALED.into() } else { String::new() };
                let _ = out.send(Out::Say(Frame::Res { id: named, status: status.as_u16(), body, signature }));
            });
        }
        Frame::Res { id: named, status, body, signature } => {
            let mut peers = app.contacts.peers.lock();
            let way = peers.get_mut(id).and_then(|peer| peer.link.as_mut()).filter(|way| way.number == number);
            let waiting = way.and_then(|way| way.waiting.remove(&named));
            if let (Some(waiting), Ok(status)) = (waiting, StatusCode::from_u16(status)) {
                let _ = waiting.send(Said { status, body: body.into(), is_sealed: signature == SEALED });
            }
        }
        Frame::Caps { duplex: 1 } => {
            let mut peers = app.contacts.peers.lock();
            if let Some(peer) = peers.get_mut(id)
                && let Some(way) = peer.link.as_mut().filter(|way| way.number == number)
            {
                way.carries = true;
                peer.news.notify_one();
            }
        }
        Frame::Caps { .. } => log!(Info, "contacts: {id} speaks another version of the link"),
        Frame::Proof { .. } => {}
    }
}
