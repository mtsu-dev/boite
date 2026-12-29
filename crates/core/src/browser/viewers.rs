//! Whoever watches a tab, and acts in it: its pictures one by one, and what a person does in them.

use super::{boiteos, failed, limits, living, presses, streams, tabs::Held};
use crate::{
    App,
    error::{Result, refuse},
    hub::ClientId,
    router::{Ctx, Routes, in_turn},
    words,
};
use ::browser::Picture;
use api::{
    Audience, DONE, Done, ThreadId, Time,
    browser::{
        self, FrameAnswer, FrameParams, Gesture, InputAnswer, InputParams, PointerAction, SelectionAnswer,
        SelectionParams, WatchParams,
    },
};
use base64::prelude::{BASE64_STANDARD, Engine};
use std::{
    collections::{HashMap, VecDeque},
    hash::{DefaultHasher, Hash, Hasher},
    sync::{Arc, atomic::AtomicU64},
    time::{Duration, Instant},
};
use tokio::{
    sync::watch,
    time::{timeout, timeout_at},
};

pub const WIDTH: u32 = 1280;
/// Of one picture at a time, for a client that asks for each.
const QUALITY_ASKED: u32 = 55;
/// How long a client that has the last picture waits for another, once the page was drawn.
const SAME: Duration = Duration::from_secs(1);
const FIRST: Duration = Duration::from_secs(5);
/// How long what a person does in a page is taken once another took its place before them.
const LATE: Duration = Duration::from_secs(5);
/// Of all clients together.
const VIEWERS: usize = 32;
/// How soon a client that asks for each picture may ask for the next.
const APART: Duration = Duration::from_millis(120);

pub fn routes(routes: &mut Routes) {
    routes.call::<browser::Stream, _>(streams::offer);
    routes.call::<browser::Frame, _>(|ctx, asked| in_turn(frame(ctx, asked)));
    routes.call::<browser::Input, _>(|ctx, asked| in_turn(input(ctx, asked)));
    routes.call::<browser::Selection, _>(selection);
    routes.call::<browser::Watch, _>(stay);
}

/// The page a picture shows, which its id says: what is done in a picture is done in that page or not at all.
#[derive(Clone, PartialEq)]
pub struct Aim {
    tab: String,
    document: u64,
    moves: u64,
    pub shown: u64,
    width: u32,
    height: u32,
}

impl Aim {
    pub fn at(held: &Held, picture: &Picture) -> Self {
        let page = held.tab.page();
        let (tab, document, moves, shown) = (held.name.clone(), page.document, page.moves, page.shown);
        Self { tab, document, moves, shown, width: picture.width, height: picture.height }
    }

    pub fn id(&self, drawn: u64) -> String {
        let Self { tab, document, moves, shown, width, height } = self;
        format!("{tab}/{document}/{moves}/{shown}/{width}/{height}/{drawn:x}")
    }

    fn read(id: &str) -> Option<Self> {
        let mut parts = id.split('/');
        let tab = parts.next()?.to_string();
        let mut number = || parts.next()?.parse::<u64>().ok();
        let (document, moves, shown) = (number()?, number()?, number()?);
        let (width, height) = (number()?.try_into().ok()?, number()?.try_into().ok()?);
        Some(Self { tab, document, moves, shown, width, height })
    }

    /// Where its page was.
    pub const fn place(&self) -> (u64, u64) {
        (self.document, self.moves)
    }

    /// What a client is told of it before its pictures.
    pub fn page(&self, held: &Held, drawn: u64) -> browser::Page {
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
pub struct Viewers(pub HashMap<(ClientId, ThreadId), Viewer>);

pub struct Viewer {
    /// Its last stream: an earlier one ends.
    pub stream: watch::Sender<String>,
    /// How many pages its streams told it of. Two of them never have the same name: what is done in a page that shows
    /// would be of one from before.
    pub told: Arc<AtomicU64>,
    asked: Option<Instant>,
    /// The pages it was shown before, and when another took the place of each.
    before: VecDeque<(String, Instant)>,
}

impl Viewers {
    pub fn replaced(&mut self, client: ClientId, thread: ThreadId, page: String) {
        let Some(viewer) = self.0.get_mut(&(client, thread)) else { return };
        viewer.before.truncate(7);
        viewer.before.push_front((page, Instant::now()));
    }

    /// Whether a page is too long ago for what is done in it.
    fn is_past(&self, client: ClientId, thread: ThreadId, page: &str) -> bool {
        let viewer = self.0.get(&(client, thread));
        let mut before = viewer.into_iter().flat_map(|viewer| &viewer.before);
        before.any(|(id, since)| id == page && since.elapsed() > LATE)
    }
}

/// Refuses who does not have the conversation open.
pub fn admit(app: &'static App, client: ClientId, thread: ThreadId) -> Result<()> {
    living(app, thread)?;
    if !app.hub.lock().watches(client, Audience::Watchers(thread)) {
        refuse!("subscribe to the active conversation before watching its browser");
    }
    let mut viewers = app.browsers.viewers.lock();
    if !viewers.0.contains_key(&(client, thread)) {
        let hub = app.hub.lock();
        viewers.0.retain(|(client, thread), _| hub.watches(*client, Audience::Watchers(*thread)));
        if viewers.0.len() >= VIEWERS {
            refuse!({ "says": "viewers-full" }, "too many remote browser viewers");
        }
        viewers.0.insert(
            (client, thread),
            Viewer { stream: watch::Sender::default(), told: Arc::default(), asked: None, before: VecDeque::new() },
        );
    }
    Ok(())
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
    if held.tab.is_hosted {
        let picture = held.tab.still(asked.max_width, quality).await.map_err(failed)?;
        return Ok(answer(&held, &picture, asked.after.as_deref(), start));
    }
    let mut screen = held.tab.watch(width, quality).await.map_err(failed)?;
    let (mut until, mut is_same) = (start + FIRST, false);
    while let Ok(picture) = timeout_at(until.into(), screen.next()).await {
        let Some(picture) = picture else { refuse!({ "says": "tab-closed" }, "that browser tab is closed") };
        match answer(&held, &picture, asked.after.as_deref(), start) {
            FrameAnswer::Same { .. } => {
                (until, is_same) = (start + SAME, true);
                screen.taken(&picture);
            }
            new => return Ok(new),
        }
    }
    // Until Chrome drew the page nobody knows what it shows.
    let Some(id) = asked.after.filter(|_| is_same) else {
        refuse!({ "says": "page-loading" }, "the page is loading; ask for the next frame")
    };
    let waited_ms = start.elapsed().as_millis() as u64;
    Ok(FrameAnswer::Same { unchanged: true, id, tab_id: held.name, at: Time::now(), waited_ms })
}

/// What a client is told of a picture since `start`, which it may have already.
fn answer(held: &Held, picture: &Picture, after: Option<&str>, start: Instant) -> FrameAnswer {
    let mut drawn = DefaultHasher::new();
    picture.jpeg.hash(&mut drawn);
    let page = Aim::at(held, picture).page(held, drawn.finish());
    let waited_ms = start.elapsed().as_millis() as u64;
    if after == Some(page.id.as_str()) {
        return FrameAnswer::Same {
            unchanged: true,
            id: page.id,
            tab_id: held.name.clone(),
            at: Time::now(),
            waited_ms,
        };
    }
    FrameAnswer::New(browser::Picture { page, base64: BASE64_STANDARD.encode(&picture.jpeg), waited_ms })
}

async fn input(ctx: Ctx, InputParams { thread_id, frame_id, mut input }: InputParams) -> Result<InputAnswer> {
    let Ctx { app, client, .. } = ctx;
    limits::check_gesture(&input)?;
    if let Gesture::Navigate { url } = &mut input {
        *url = boiteos::meant(app, thread_id, std::mem::take(url));
    }
    admit(app, client, thread_id)?;
    let (viewer, done) = ((client, thread_id), InputAnswer { ok: true, picker: None });
    let is_up = matches!(input, Gesture::Pointer { action: PointerAction::Up, .. });
    let is_of_tab = is_of_tab(&input);
    let Some((aim, held)) = aimed(app, viewer, &frame_id, is_of_tab)? else {
        // The link of a viewer may stall while they drag: the page is let go of all the same.
        let press = if is_up { app.browsers.presses.lock().lift(viewer) } else { None };
        let Some(press) = press else {
            refuse!({ "says": "page-stale" }, "refresh the live browser before interacting")
        };
        press.let_go().await;
        return Ok(done);
    };
    if is_own(&input) {
        app.browsers.edit(thread_id, &held.name, |held| held.used = Some(Instant::now()));
    }
    let is_pointer = matches!(input, Gesture::Pointer { .. });
    let elsewhere = if is_pointer { app.browsers.presses.lock().lift_elsewhere(viewer, &held.tab) } else { None };
    if let Some(press) = elsewhere {
        press.let_go().await;
        if is_up {
            return Ok(done);
        }
    }
    if size_of(&input).is_some_and(|size| size != (aim.width, aim.height)) {
        refuse!({ "says": "page-resized" }, "the browser viewport changed; refresh before tapping");
    }
    // Many a page changes its address at each letter written in it, and has the keyboard where it was.
    let is_written =
        matches!(input, Gesture::Text { .. } | Gesture::Key { .. } | Gesture::Press { .. } | Gesture::SelectAll);
    let there = {
        let page = held.tab.page();
        page.document == aim.document && (is_written || page.moves == aim.moves)
    };
    if !there && !is_of_tab && !is_up {
        refuse!({ "says": "page-changed" }, "the page changed; wait for a fresh frame before interacting");
    }
    if is_of_tab {
        held.tab.show_again();
    }
    let picker = held.tab.gesture(&input, aim.width, aim.height).await.map_err(failed)?;
    presses::follow(app, viewer, &held.tab, input);
    Ok(InputAnswer { ok: true, picker })
}

/// The page of a picture, while what is done in that picture still counts. What is about its tab always does.
fn aimed(
    app: &'static App,
    (client, thread): (ClientId, ThreadId),
    id: &str,
    is_of_tab: bool,
) -> Result<Option<(Aim, Held)>> {
    let is_past = !is_of_tab && app.browsers.viewers.lock().is_past(client, thread, id);
    let Some(aim) = Aim::read(id).filter(|_| !is_past) else { return Ok(None) };
    let held = app.browsers.held(thread, Some(&aim.tab))?;
    let is_shown = is_of_tab || held.tab.page().shown == aim.shown;
    Ok(is_shown.then_some((aim, held)))
}

/// Whether it is about the tab and not about a place in its page: it is done whatever the page shows, and however old
/// the picture is that the person had before them.
fn is_of_tab(input: &Gesture) -> bool {
    matches!(
        input,
        Gesture::Viewport { .. }
            | Gesture::ResetViewport
            | Gesture::Navigate { .. }
            | Gesture::History { .. }
            | Gesture::Reload
    )
}

/// The size of the picture that a point is in.
fn size_of(input: &Gesture) -> Option<(u32, u32)> {
    match input {
        Gesture::Tap { width, height, .. }
        | Gesture::Drag { width, height, .. }
        | Gesture::Choose { width, height, .. }
        | Gesture::Pointer { width, height, .. } => Some((*width, *height)),
        _ => None,
    }
}

/// Whether a person did it, not their mouse on its way over the page nor their panel.
fn is_own(input: &Gesture) -> bool {
    !matches!(
        input,
        Gesture::Viewport { .. }
            | Gesture::ResetViewport
            | Gesture::Pointer { action: PointerAction::Move, buttons: None | Some(0), .. }
    )
}

async fn selection(
    Ctx { app, client, .. }: Ctx,
    SelectionParams { thread_id, frame_id }: SelectionParams,
) -> Result<SelectionAnswer> {
    admit(app, client, thread_id)?;
    let aimed = aimed(app, (client, thread_id), &frame_id, false)?;
    let Some((_, held)) = aimed else { refuse!({ "says": "page-stale" }, "refresh the live browser before copying") };
    timeout(FIRST, held.tab.selection()).await.map_err(anyhow::Error::from)?.map_err(failed)
}

/// The desktop app says it again every few seconds while it shows one of its views, which sleeps as any tab once nobody
/// says so.
async fn stay(Ctx { app, client, .. }: Ctx, WatchParams { thread_id, tab_id }: WatchParams) -> Result<Done> {
    admit(app, client, thread_id)?;
    app.browsers.held(thread_id, Some(&tab_id))?.tab.wake().await.map_err(failed)?;
    Ok(DONE)
}
