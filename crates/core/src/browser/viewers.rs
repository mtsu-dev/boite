//! Whoever watches a tab, and acts in it: its pictures on a socket of their own, and what a person does in them.

use super::{Held, failed};
use crate::{
    App,
    error::{Result, refuse},
    hub::ClientId,
    router::{Ctx, Routes},
    server::Body,
};
use ::browser::Picture;
use api::{
    DONE, Done, ThreadId, Time,
    browser::{
        self, FrameAnswer, FrameParams, Gesture, InputAnswer, InputParams, SelectionAnswer, SelectionParams,
        StreamAsked, StreamParams, StreamPath, StreamTold, WatchParams,
    },
    threads::Thread,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{SinkExt, StreamExt};
use hyper::{Request, Response, StatusCode, body::Incoming};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    time::{Duration, Instant},
};
use tokio::{
    sync::watch,
    time::{interval, timeout, timeout_at},
};
use yawc::{Frame as WebFrame, HttpStream, OpCode, Options, WebSocket, close::CloseCode};

/// Where the sockets of pictures are opened.
pub const ROUTE: &str = "/browser-stream/";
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
/// How long a tab is of the person who acts in it, after the last thing they did.
const HOLD: Duration = Duration::from_secs(15);

/// Why a socket of pictures closes, as its client understands it.
const GONE: (u16, &str) = (4404, "tab closed");
const AGAIN: (u16, &str) = (1012, "reconnect");
const LEFT: (u16, &str) = (1000, "viewer gone");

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
            title: page.title.chars().take(200).collect(),
            width: self.width,
            height: self.height,
            at: Time::now(),
            url: page.url.clone(),
            sizing: page.sizing,
        }
    }
}

fn person(app: &'static App, thread: ThreadId) -> Result<()> {
    if app.read(|view| view.get::<Thread>(thread))?.archived {
        refuse!("This conversation is put away; its browser is closed.");
    }
    Ok(())
}

fn within(name: &str, given: Option<u32>, usual: u32, least: u32, most: u32) -> Result<u32> {
    match given {
        Some(given) if !(least..=most).contains(&given) => {
            refuse!("{name} must be from {least} to {most}, not {given}.")
        }
        given => Ok(given.unwrap_or(usual)),
    }
}

async fn offer(Ctx { app, client, .. }: Ctx, asked: StreamParams) -> Result<StreamPath> {
    person(app, asked.thread_id)?;
    let width = within("maxWidth", asked.max_width, WIDTH, 160, 3840)?;
    let quality = within("quality", asked.quality, QUALITY, 20, 100)?;
    let held = app.browsers.held(asked.thread_id, asked.tab_id.as_deref())?;
    let id = String::from_utf8_lossy(&api::random::<32>("")).into_owned();
    let mut tickets = app.browsers.tickets.lock();
    let now = Instant::now();
    tickets.retain(|ticket| ticket.until > now);
    tickets.push(Ticket { id: id.clone(), until: now + TICKET, client, held, width, quality });
    Ok(StreamPath { path: format!("{ROUTE}{id}") })
}

/// Opens the socket of a ticket, or gives `None` when there is no such ticket.
pub fn upgrade(
    app: &'static App,
    request: &mut Request<Incoming>,
    door: watch::Receiver<()>,
) -> Option<Response<Body>> {
    let id = request.uri().path().strip_prefix(ROUTE)?;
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
    Ticket { client, held, width, quality, .. }: &Ticket,
    socket: &mut WebSocket<HttpStream>,
    mut door: watch::Receiver<()>,
) -> (u16, &'static str) {
    let Ok(mut screen) = held.tab.watch(*width, *quality).await else { return AGAIN };
    let (mut news, mut ping, mut heard) = (held.tab.changes(), interval(PING), Instant::now());
    let (mut sent, mut waiting): (Option<Picture>, Option<Picture>) = (None, None);
    let mut shown: Option<(Aim, browser::Page)> = None;
    loop {
        tokio::select! {
            picture = screen.next() => match picture {
                Some(picture) => drop(waiting.replace(picture).map(|late| screen.taken(&late))),
                None => return GONE,
            },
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
        if !app.hub.lock().knows(*client) {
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
async fn frame(Ctx { app, .. }: Ctx, asked: FrameParams) -> Result<FrameAnswer> {
    person(app, asked.thread_id)?;
    let width = within("maxWidth", asked.max_width, WIDTH, 160, 3840)?;
    let quality = within("quality", asked.quality, QUALITY_ASKED, 20, 80)?;
    let held = app.browsers.held(asked.thread_id, asked.tab_id.as_deref())?;
    let start = Instant::now();
    let mut screen = held.tab.watch(width, quality).await.map_err(failed)?;
    let until = start + if asked.after.is_some() { SAME } else { FIRST };
    while let Ok(picture) = timeout_at(until.into(), screen.next()).await {
        let Some(picture) = picture else { refuse!("This browser tab is closed.") };
        let mut drawn = DefaultHasher::new();
        picture.jpeg.hash(&mut drawn);
        let page = Aim::at(&held, &picture).page(&held, drawn.finish());
        if asked.after.as_ref() != Some(&page.id) {
            let waited_ms = start.elapsed().as_millis() as u64;
            return Ok(FrameAnswer::New(browser::Picture { page, base64: STANDARD.encode(&picture.jpeg), waited_ms }));
        }
        screen.taken(&picture);
    }
    let Some(id) = asked.after else { refuse!("The page shows nothing yet; ask again.") };
    let waited_ms = start.elapsed().as_millis() as u64;
    Ok(FrameAnswer::Same { unchanged: true, id, tab_id: held.name, at: Time::now(), waited_ms })
}

async fn input(Ctx { app, .. }: Ctx, InputParams { thread_id, frame_id, input }: InputParams) -> Result<InputAnswer> {
    person(app, thread_id)?;
    super::limits::check_gesture(&input)?;
    let (aim, held) = aimed(app, thread_id, &frame_id)?;
    if is_own(&input) {
        app.browsers.used(thread_id, &held);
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
        refuse!("The page changed; look at it again before you act in it.");
    }
    let picker = held.tab.gesture(&input, aim.width, aim.height).await.map_err(failed)?;
    Ok(InputAnswer { ok: true, picker })
}

fn aimed(app: &'static App, thread: ThreadId, id: &str) -> Result<(Aim, Held)> {
    let Some(aim) = Aim::read(id) else { refuse!("frameId must be that of a picture of the browser.") };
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
    Ctx { app, .. }: Ctx,
    SelectionParams { thread_id, frame_id }: SelectionParams,
) -> Result<SelectionAnswer> {
    person(app, thread_id)?;
    let (_, held) = aimed(app, thread_id, &frame_id)?;
    timeout(FIRST, held.tab.selection()).await.map_err(anyhow::Error::from)?.map_err(failed)
}

async fn stay(Ctx { app, .. }: Ctx, WatchParams { thread_id, tab_id }: WatchParams) -> Result<Done> {
    person(app, thread_id)?;
    app.browsers.held(thread_id, Some(&tab_id))?;
    Ok(DONE)
}

/// Refuses what an agent would do in a page that a person uses now: it would take their keyboard away.
pub fn yields(held: &Held, action: &browser::Action) -> Result<()> {
    use browser::Action;
    let moves = matches!(
        action,
        Action::Open { .. }
            | Action::Navigate { .. }
            | Action::Close { manual: false }
            | Action::History { .. }
            | Action::Click(_)
            | Action::Hover { .. }
            | Action::Focus { .. }
            | Action::Scrollintoview { .. }
            | Action::Check { .. }
            | Action::Uncheck { .. }
            | Action::Fill { .. }
            | Action::Type { .. }
            | Action::Select { .. }
            | Action::Press { .. }
            | Action::Scroll { .. }
            | Action::Resize { .. }
            | Action::ResetViewport
            | Action::Preset { .. }
            | Action::Appearance { .. }
    );
    let since = held.used.map(|used| used.elapsed()).filter(|since| *since < HOLD);
    if let Some(since) = since.filter(|_| moves) {
        refuse!(
            "The user is using browser tab {} in the panel (last input {} s ago), so nothing was done there. Wait for \
             their answer, or for {} s without input. Snapshot and other reads still work, and another tab is free.",
            held.name,
            since.as_secs(),
            (HOLD - since).as_secs() + 1
        );
    }
    Ok(())
}
