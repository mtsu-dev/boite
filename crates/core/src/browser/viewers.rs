//! Whoever watches a tab, and acts in it: its pictures on a socket of their own, and what a person does in them.

use super::{failed, limits, living, tabs::Held};
use crate::{
    App,
    error::{Result, refuse},
    hub::ClientId,
    router::{Ctx, Routes},
    server::Body,
    token, words,
};
use ::browser::Picture;
use api::{
    Audience, DONE, Done, ThreadId, Time,
    browser::{
        self, FrameAnswer, FrameParams, Gesture, InputAnswer, InputParams, STREAM, SelectionAnswer, SelectionParams,
        StreamAsked, StreamParams, StreamPath, StreamTold, WatchParams, stream_close,
    },
};
use base64::prelude::{BASE64_STANDARD, Engine};
use futures_util::{SinkExt, StreamExt};
use hyper::{Request, Response, StatusCode, body::Incoming};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    time::{Duration, Instant},
};
use tokio::{
    sync::watch,
    time::{interval, timeout, timeout_at},
};
use yawc::{Frame as WebFrame, HttpStream, OpCode, Options, WebSocket, close::CloseCode};

const TICKET: Duration = Duration::from_secs(30);
const WIDTH: u32 = 1280;
const QUALITY: u32 = 70;
/// Of one picture at a time, for a client that asks for each.
const QUALITY_ASKED: u32 = 55;
/// How long a client that has the last picture waits for another.
const SAME: Duration = Duration::from_secs(1);
const FIRST: Duration = Duration::from_secs(5);
/// How often a viewer is asked whether it still is there, and how long its silence may last.
const PING: Duration = Duration::from_secs(25);
const SILENCE: Duration = Duration::from_secs(70);
/// Of all clients together.
const VIEWERS: usize = 32;
/// How soon a client that asks for each picture may ask for the next.
const APART: Duration = Duration::from_millis(120);

/// Why a socket of pictures closes, as its client understands it.
const GONE: (u16, &str) = (stream_close::TAB_GONE, "tab closed");
const AGAIN: (u16, &str) = (1012, "reconnect");
const LEFT: (u16, &str) = (1000, "viewer gone");
const REPLACED: (u16, &str) = (1000, "replaced");

pub fn routes(routes: &mut Routes) {
    routes.call::<browser::Stream, _>(offer);
    routes.call::<browser::Frame, _>(frame);
    routes.call::<browser::Input, _>(input);
    routes.call::<browser::Selection, _>(selection);
    routes.call::<browser::Watch, _>(stay);
}

/// A socket that somebody may open, once.
pub struct Ticket {
    id: String,
    until: Instant,
    client: ClientId,
    thread: ThreadId,
    held: Held,
    width: u32,
    quality: u32,
}

/// The page a picture shows, which its id says: what is done in a picture is done in that page or not at all.
#[derive(Clone, PartialEq)]
struct Aim {
    tab: String,
    document: u64,
    moves: u64,
    width: u32,
    height: u32,
}

impl Aim {
    fn at(held: &Held, picture: &Picture) -> Self {
        let page = held.tab.page();
        let (tab, document, moves) = (held.name.clone(), page.document, page.moves);
        Self { tab, document, moves, width: picture.width, height: picture.height }
    }

    fn id(&self, drawn: u64) -> String {
        let Self { tab, document, moves, width, height } = self;
        format!("{tab}/{document}/{moves}/{width}/{height}/{drawn:x}")
    }

    fn read(id: &str) -> Option<Self> {
        let mut parts = id.split('/');
        let tab = parts.next()?.to_string();
        let mut number = || parts.next()?.parse::<u64>().ok();
        let (document, moves) = (number()?, number()?);
        let (width, height) = (number()?.try_into().ok()?, number()?.try_into().ok()?);
        Some(Self { tab, document, moves, width, height })
    }

    /// What a client is told of it before its pictures.
    fn page(&self, held: &Held, drawn: u64) -> browser::Page {
        let page = held.tab.page();
        browser::Page {
            id: self.id(drawn),
            tab_id: self.tab.clone(),
            title: words::start(&page.title, 200),
            width: self.width,
            height: self.height,
            at: Time::now(),
            url: page.url.clone(),
            sizing: page.sizing,
        }
    }
}

/// Whoever watches a conversation, by its last look at it.
#[derive(Default)]
pub struct Viewers(HashMap<(ClientId, ThreadId), Viewer>);

struct Viewer {
    /// Its last stream: an earlier one ends.
    stream: watch::Sender<String>,
    asked: Option<Instant>,
}

/// Refuses who does not have the conversation open.
fn admit(app: &'static App, client: ClientId, thread: ThreadId) -> Result<()> {
    living(app, thread)?;
    if !app.hub.lock().watches(client, Audience::Watchers(thread)) {
        refuse!("subscribe to the active conversation before watching its browser");
    }
    let mut viewers = app.browsers.viewers.lock();
    if !viewers.0.contains_key(&(client, thread)) {
        let hub = app.hub.lock();
        viewers.0.retain(|(client, thread), _| hub.watches(*client, Audience::Watchers(*thread)));
        if viewers.0.len() >= VIEWERS {
            refuse!("too many remote browser viewers");
        }
        viewers.0.insert((client, thread), Viewer { stream: watch::Sender::default(), asked: None });
    }
    Ok(())
}

async fn offer(Ctx { app, client, .. }: Ctx, asked: StreamParams) -> Result<StreamPath> {
    limits::check_view("stream", asked.max_width, asked.quality, 100)?;
    admit(app, client, asked.thread_id)?;
    let (width, quality) = (asked.max_width.unwrap_or(WIDTH), asked.quality.unwrap_or(QUALITY));
    let held = app.browsers.held(asked.thread_id, asked.tab_id.as_deref())?;
    let id = token::id::<32>("");
    let mut tickets = app.browsers.tickets.lock();
    let now = Instant::now();
    tickets.retain(|ticket| ticket.until > now);
    let thread = asked.thread_id;
    tickets.push(Ticket { id: id.clone(), until: now + TICKET, client, thread, held, width, quality });
    Ok(StreamPath { path: format!("{STREAM}{id}") })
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
    tokio::spawn(async move {
        let Ok(mut socket) = socket.await else { return };
        let (code, reason) = push(app, &ticket, &mut socket, door).await;
        ticket.held.tab.let_go().await;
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
    Ticket { id, client, thread, held, width, quality, .. }: &Ticket,
    socket: &mut WebSocket<HttpStream>,
    mut door: watch::Receiver<()>,
) -> (u16, &'static str) {
    let mut last = {
        let viewers = app.browsers.viewers.lock();
        let Some(viewer) = viewers.0.get(&(*client, *thread)) else { return LEFT };
        viewer.stream.send_replace(id.clone());
        viewer.stream.subscribe()
    };
    let Ok(mut screen) = held.tab.watch(*width, *quality).await else { return AGAIN };
    let (mut news, mut ping, mut heard) = (held.tab.changes(), interval(PING), Instant::now());
    let (mut sent, mut waiting): (Option<Picture>, Option<Picture>) = (None, None);
    let mut shown: Option<(Aim, browser::Page)> = None;
    loop {
        tokio::select! {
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
            Ok(()) = news.changed() => {}
            _ = ping.tick() => {
                if heard.elapsed() > SILENCE || socket.send(WebFrame::ping("boite")).await.is_err() {
                    return LEFT;
                }
            }
            _ = door.changed() => return LEFT,
        }
        if !app.hub.lock().watches(*client, Audience::Watchers(*thread)) {
            return LEFT;
        }
        let picture = if sent.is_none() { waiting.take() } else { None };
        // A page that is another waits for its picture. The same one with another title does not.
        let aim = match (&picture, &shown) {
            (Some(picture), _) => Aim::at(held, picture),
            (None, Some((aim, _))) => aim.clone(),
            (None, None) => continue,
        };
        let page = aim.page(held, 0);
        let is_told = shown.as_ref().is_some_and(|(_, last)| browser::Page { at: last.at, ..page.clone() } == *last);
        if !is_told {
            let told = serde_json::to_string(&StreamTold::Page { page: page.clone() }).expect("a page is JSON");
            if socket.send(WebFrame::text(told)).await.is_err() {
                return LEFT;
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

/// One picture, or the word that nothing changed since the one the client has.
async fn frame(Ctx { app, client, .. }: Ctx, asked: FrameParams) -> Result<FrameAnswer> {
    limits::check_view("frame", asked.max_width, asked.quality, 80)?;
    if asked.after.as_ref().is_some_and(|after| !(1..=100).contains(&after.len())) {
        refuse!("remote frame after must be the id of a frame, 1 to 100 characters");
    }
    admit(app, client, asked.thread_id)?;
    if let Some(viewer) = app.browsers.viewers.lock().0.get_mut(&(client, asked.thread_id)) {
        let now = Instant::now();
        if viewer.asked.is_some_and(|before| now - before < APART) {
            refuse!("wait before requesting another browser frame");
        }
        viewer.asked = Some(now);
    }
    let (width, quality) = (asked.max_width.unwrap_or(WIDTH), asked.quality.unwrap_or(QUALITY_ASKED));
    let held = app.browsers.held(asked.thread_id, asked.tab_id.as_deref())?;
    let start = Instant::now();
    let mut screen = held.tab.watch(width, quality).await.map_err(failed)?;
    let until = start + if asked.after.is_some() { SAME } else { FIRST };
    while let Ok(picture) = timeout_at(until.into(), screen.next()).await {
        let Some(picture) = picture else { refuse!("that browser tab is closed") };
        let mut drawn = DefaultHasher::new();
        picture.jpeg.hash(&mut drawn);
        let page = Aim::at(&held, &picture).page(&held, drawn.finish());
        if asked.after.as_ref() != Some(&page.id) {
            let waited_ms = start.elapsed().as_millis() as u64;
            return Ok(FrameAnswer::New(browser::Picture {
                page,
                base64: BASE64_STANDARD.encode(&picture.jpeg),
                waited_ms,
            }));
        }
        screen.taken(&picture);
    }
    let Some(id) = asked.after else { refuse!("the page is loading; ask for the next frame") };
    let waited_ms = start.elapsed().as_millis() as u64;
    Ok(FrameAnswer::Same { unchanged: true, id, tab_id: held.name, at: Time::now(), waited_ms })
}

async fn input(ctx: Ctx, InputParams { thread_id, frame_id, input }: InputParams) -> Result<InputAnswer> {
    let Ctx { app, client, .. } = ctx;
    limits::check_gesture(&input)?;
    admit(app, client, thread_id)?;
    let (aim, held) = aimed(app, thread_id, &frame_id)?;
    if is_own(&input) {
        app.browsers.edit(thread_id, &held.name, |held| held.used = Some(Instant::now()));
    }
    let there = held.tab.page().document == aim.document && held.tab.page().moves == aim.moves;
    // What is about the tab and not about a place in its page is done whatever it shows.
    let anywhere = matches!(
        input,
        Gesture::Viewport { .. }
            | Gesture::ResetViewport
            | Gesture::Navigate { .. }
            | Gesture::History { .. }
            | Gesture::Reload
            | Gesture::Pointer { action: browser::PointerAction::Up, .. }
    );
    if !there && !anywhere {
        refuse!("the page changed; wait for a fresh frame before interacting");
    }
    let picker = held.tab.gesture(&input, aim.width, aim.height).await.map_err(failed)?;
    Ok(InputAnswer { ok: true, picker })
}

fn aimed(app: &'static App, thread: ThreadId, id: &str) -> Result<(Aim, Held)> {
    let Some(aim) = Aim::read(id) else { refuse!("refresh the live browser before interacting") };
    let held = app.browsers.held(thread, Some(&aim.tab))?;
    Ok((aim, held))
}

/// Whether a person did it, not their mouse on its way over the page nor their panel.
fn is_own(input: &Gesture) -> bool {
    !matches!(
        input,
        Gesture::Viewport { .. }
            | Gesture::ResetViewport
            | Gesture::Pointer { action: browser::PointerAction::Move, buttons: None | Some(0), .. }
    )
}

async fn selection(
    Ctx { app, client, .. }: Ctx,
    SelectionParams { thread_id, frame_id }: SelectionParams,
) -> Result<SelectionAnswer> {
    admit(app, client, thread_id)?;
    let Ok((_, held)) = aimed(app, thread_id, &frame_id) else {
        refuse!("refresh the live browser before copying")
    };
    timeout(FIRST, held.tab.selection()).await.map_err(anyhow::Error::from)?.map_err(failed)
}

async fn stay(Ctx { app, client, .. }: Ctx, WatchParams { thread_id, tab_id }: WatchParams) -> Result<Done> {
    admit(app, client, thread_id)?;
    app.browsers.held(thread_id, Some(&tab_id))?;
    Ok(DONE)
}
