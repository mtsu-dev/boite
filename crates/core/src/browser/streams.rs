//! The pictures of a tab on a socket of their own, which a client opens with a ticket.

use super::{
    limits,
    tabs::Held,
    viewers::{Aim, WIDTH, admit},
};
use crate::{App, error::Result, hub::ClientId, router::Ctx, server::Body, token};
use ::browser::Picture;
use api::{
    Audience, ThreadId,
    browser::{self, STREAM, StreamAsked, StreamParams, StreamPath, StreamTold, stream_close},
};
use futures_util::{SinkExt, StreamExt};
use hyper::{Request, Response, StatusCode, body::Incoming};
use std::{
    sync::atomic::Ordering::Relaxed,
    time::{Duration, Instant},
};
use tokio::{
    sync::watch,
    time::{interval, sleep_until},
};
use yawc::{Frame as WebFrame, HttpStream, OpCode, Options, WebSocket, close::CloseCode};

const TICKET: Duration = Duration::from_secs(30);
const QUALITY: u32 = 70;
/// How often a viewer is asked whether it still is there, and how long its silence may last.
const PING: Duration = Duration::from_secs(25);
const SILENCE: Duration = Duration::from_secs(70);
/// Chrome does not always draw a page again that only went to another address, and nothing done in the picture from before
/// counts: it is drawn again by then.
const TURNS: Duration = Duration::from_millis(300);

/// Why a socket of pictures closes, as its client understands it.
const GONE: (u16, &str) = (stream_close::TAB_GONE, "tab closed");
const AGAIN: (u16, &str) = (1012, "reconnect");
const REFUSED: (u16, &str) = (1008, "not subscribed");
const LEFT: (u16, &str) = (1000, "viewer gone");
const REPLACED: (u16, &str) = (1000, "replaced");

/// A socket that somebody may open, once.
pub struct Ticket {
    id: String,
    until: Instant,
    client: ClientId,
    thread: ThreadId,
    tab: String,
    width: u32,
    quality: u32,
}

pub async fn offer(Ctx { app, client, .. }: Ctx, asked: StreamParams) -> Result<StreamPath> {
    limits::check_view("stream", asked.max_width, asked.quality, 100)?;
    admit(app, client, asked.thread_id)?;
    let (width, quality) = (asked.max_width.unwrap_or(WIDTH), asked.quality.unwrap_or(QUALITY));
    let held = app.browsers.held(asked.thread_id, asked.tab_id.as_deref())?;
    if held.tab.is_hosted {
        return Ok(StreamPath::Pull { pull: true });
    }
    let id = token::id::<32>("");
    let mut tickets = app.browsers.tickets.lock();
    let now = Instant::now();
    tickets.retain(|ticket| ticket.until > now);
    let thread = asked.thread_id;
    tickets.push(Ticket { id: id.clone(), until: now + TICKET, client, thread, tab: held.name, width, quality });
    Ok(StreamPath::Open { path: format!("{STREAM}{id}") })
}

/// Opens the socket of a ticket, or gives `None` when there is no such ticket.
pub fn upgrade(
    app: &'static App,
    request: &mut Request<Incoming>,
    door: watch::Receiver<()>,
) -> Option<Response<Body>> {
    let id = request.uri().path().strip_prefix(STREAM)?;
    let ticket = {
        let mut tickets = app.browsers.tickets.lock();
        let at = tickets.iter().position(|ticket| ticket.id == id && ticket.until > Instant::now())?;
        tickets.swap_remove(at)
    };
    // Pictures are compressed already, and a client says little.
    let options = Options::default().with_limits(4096, 4096).without_compression();
    let (response, socket) = WebSocket::upgrade_with_options(request, options).ok()?;
    host::task::spawn(async move {
        let Ok(mut socket) = socket.await else { return };
        // Another tab has the name when its profile was changed meanwhile.
        let (code, reason) = match app.browsers.held(ticket.thread, Some(&ticket.tab)) {
            Ok(held) => push(app, &ticket, &held, &mut socket, door).await,
            Err(_) => GONE,
        };
        let _ = socket.send(WebFrame::close(CloseCode::from(code), reason)).await;
        let _ = socket.close().await;
    });
    let mut response = response.map(|_| Body::default());
    *response.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
    Some(response)
}

/// Sends the pictures of a tab, each once the client has the one before. Of those that come meanwhile only the last
/// is kept, so that a slow link shows fewer pictures and never late ones.
async fn push(
    app: &'static App,
    Ticket { id, client, thread, width, quality, .. }: &Ticket,
    held: &Held,
    socket: &mut WebSocket<HttpStream>,
    mut door: watch::Receiver<()>,
) -> (u16, &'static str) {
    let (mut last, told) = {
        let viewers = app.browsers.viewers.lock();
        let Some(viewer) = viewers.0.get(&(*client, *thread)) else { return LEFT };
        viewer.stream.send_replace(id.clone());
        (viewer.stream.subscribe(), viewer.told.clone())
    };
    let Ok(mut screen) = held.tab.watch(*width, *quality).await else { return AGAIN };
    let (mut news, mut ping, mut heard) = (held.tab.changes(), interval(PING), Instant::now());
    let (mut sent, mut waiting): (Option<Picture>, Option<Picture>) = (None, None);
    let mut shown: Option<(Aim, browser::Page)> = None;
    // The place that it was last drawn again for, and when it is for the one where it is now.
    let (mut drawn, mut turns) = (None, None);
    loop {
        let place = held.tab.page().place();
        let is_behind = shown.as_ref().is_some_and(|(aim, _)| aim.place() != place) && drawn != Some(place);
        turns = turns.filter(|_| is_behind).or((is_behind && sent.is_none()).then(|| Instant::now() + TURNS));
        tokio::select! {
            () = sleep_until(turns.unwrap_or_else(Instant::now).into()), if turns.is_some() => {
                drawn = Some(place);
                screen.again();
            }
            picture = screen.next() => match picture {
                Some(picture) => drop(waiting.replace(picture).map(|late| screen.taken(&late))),
                // Another tab has its name, with the sign-ins of another profile.
                None if app.browsers.held(*thread, Some(&held.name)).is_ok_and(|now| now.tab.id != held.tab.id) => {
                    return AGAIN;
                }
                None => return GONE,
            },
            true = async { last.wait_for(|last| last != id).await.is_ok() } => return REPLACED,
            said = socket.next() => {
                heard = Instant::now();
                match said {
                    Some(frame) if frame.opcode() == OpCode::Text => match serde_json::from_slice(frame.payload()) {
                        Ok(StreamAsked::Ack) => drop(sent.take().map(|picture| screen.taken(&picture))),
                        Ok(StreamAsked::Size { max_width }) => screen.resize(max_width.clamp(160, 3840)),
                        Err(_) => {}
                    },
                    Some(frame) if frame.opcode() != OpCode::Close => {}
                    Some(_) | None => return LEFT,
                }
            }
            Ok(()) = news.changed() => {
                let looks = news.borrow_and_update().shown;
                if shown.as_ref().is_some_and(|(aim, _)| aim.shown != looks) {
                    shown = None;
                    waiting = None;
                    screen.again();
                }
            }
            _ = ping.tick() => {
                if heard.elapsed() > SILENCE || socket.send(WebFrame::ping("boite")).await.is_err() {
                    return LEFT;
                }
            }
            _ = door.changed() => return LEFT,
        }
        if !app.hub.lock().watches(*client, Audience::Watchers(*thread)) {
            return REFUSED;
        }
        // Its process ended. Whoever comes again has it load again.
        if held.tab.page().crashed {
            return AGAIN;
        }
        let picture = if sent.is_none() { waiting.take() } else { None };
        // A page that is another waits for its picture. The same one with another title does not.
        let aim = match (&picture, &shown) {
            (Some(picture), _) => Aim::at(held, picture),
            (None, Some((aim, _))) => aim.clone(),
            (None, None) => continue,
        };
        let mut page = aim.page(held, 0);
        // Its name says how many there were, and nothing of the page.
        let is_told = shown.as_ref().is_some_and(|(before, last)| {
            *before == aim && browser::Page { at: last.at, id: last.id.clone(), ..page.clone() } == *last
        });
        if !is_told {
            page.id = aim.id(told.fetch_add(1, Relaxed));
            let said = serde_json::to_string(&StreamTold::Page { page: page.clone() }).expect("a page is JSON");
            if socket.send(WebFrame::text(said)).await.is_err() {
                return LEFT;
            }
            if let Some((_, last)) = shown.take() {
                app.browsers.viewers.lock().replaced(*client, *thread, last.id);
            }
            shown = Some((aim, page));
        }
        if let Some(mut picture) = picture {
            let jpeg = std::mem::take(&mut picture.jpeg);
            if socket.send(WebFrame::binary(jpeg)).await.is_err() {
                return LEFT;
            }
            sent = Some(picture);
        }
    }
}
