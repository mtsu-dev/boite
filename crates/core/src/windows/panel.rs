//! The window that a conversation's panel shows. Nothing is captured until somebody looks, and a while after the last
//! one did the window is let go.

use super::{
    Rights, active, capture, granted, is_same,
    picture::{self, fit},
    process, told,
};
use crate::{
    App, artifacts,
    attachments::in_background,
    error::{Error, Result, log, refuse},
    router::Ctx,
    store::Tx,
};
use api::{
    ThreadId, Time,
    messages::Part,
    threads::Thread,
    windows::{CaptureKind, Changed, FrameParams, Framed, Taken, WatchParams, Watched, Watching, WindowId},
};
use host::windows::{Trouble, View, Window};
use image::RgbImage;
use parking_lot::Mutex;
use serde_json::json;
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hasher as _},
    ops::RangeInclusive,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::time::sleep;

/// All who look within this time see one picture.
const SHARED: Duration = Duration::from_millis(200);
/// How long a window is held for the next look.
const HELD: Duration = Duration::from_secs(10);
/// How often its number is made sure to be that of the same window still.
const SURE: Duration = Duration::from_secs(2);

const WIDTHS: RangeInclusive<u32> = 160..=3840;
const QUALITIES: RangeInclusive<u8> = 30..=90;

#[derive(Default)]
pub struct Panels(Mutex<HashMap<ThreadId, Arc<Panel>>>);

struct Panel {
    window: Window,
    /// The project allows its program, rather than a person this once.
    is_allowed: bool,
    opened_at: Time,
    look: Mutex<Option<Look>>,
}

/// A window that somebody looks at.
struct Look {
    view: View,
    used: Instant,
    /// When it was last made sure that the window is the same.
    sure: Instant,
    shown: Option<Arc<Shown>>,
}

struct Shown {
    picture: RgbImage,
    /// The same for the same picture.
    hash: u64,
    at: Instant,
}

impl Panels {
    fn get(&self, thread: ThreadId) -> Option<Arc<Panel>> {
        self.0.lock().get(&thread).cloned()
    }

    /// What a client may know of a panel. What the project allows now decides about the title.
    pub fn shown(&self, thread: ThreadId, rights: &Rights) -> Option<Watched> {
        let panel = self.get(thread)?;
        Some(Watched {
            window_id: WindowId(panel.window.id),
            process: process(&panel.window),
            title: rights.allows(&panel.window).then(|| panel.window.title.clone()),
            opened_at: panel.opened_at,
        })
    }
}

pub async fn watch(ctx: Ctx, asked: WatchParams) -> Result<Watching> {
    let (app, thread) = (ctx.app, active(ctx.app, asked.thread_id)?);
    let (window, is_allowed) = granted(ctx, &thread, &asked.target, CaptureKind::Stream).await?;
    // It may have been put away while a person made up their mind.
    active(app, thread.id)?;
    let panel = Panel { window, is_allowed, opened_at: Time::now(), look: Mutex::default() };
    app.windows.panels.0.lock().insert(thread.id, Arc::new(panel));
    let Some(watch) = app.write(|tx| tell(tx, &thread))? else {
        refuse!({ "says": "panel-closed" }, "The panel was closed meanwhile.")
    };
    Ok(Watching { watch })
}

fn tell(tx: &mut Tx, thread: &Thread) -> Result<Option<Watched>> {
    let watch = tx.app.windows.panels.shown(thread.id, &Rights::of(tx, thread)?);
    tx.emit(&Changed { thread_id: thread.id, watch: watch.clone() });
    Ok(watch)
}

/// Empties the panel. Gives whether it showed anything.
pub fn close(tx: &mut Tx, thread: ThreadId) -> bool {
    let had = tx.app.windows.panels.0.lock().remove(&thread).is_some();
    if had {
        tx.emit(&Changed { thread_id: thread, watch: None });
    }
    had
}

pub async fn frame(ctx: Ctx, asked: FrameParams) -> Result<Framed> {
    let (app, thread) = (ctx.app, active(ctx.app, asked.thread_id)?);
    let width = asked.max_width.unwrap_or(api::windows::USUAL);
    let quality = asked.quality.unwrap_or(70);
    if !WIDTHS.contains(&width) || !QUALITIES.contains(&quality) {
        let expected = format!("maxWidth from {WIDTHS:?} and quality from {QUALITIES:?}");
        return Err(Error::Invalid(format!("windows.frame: expected {expected}")));
    }
    let Some(panel) = app.windows.panels.get(thread.id).filter(|panel| panel.window.id == asked.window_id.0) else {
        return Err(not_shown());
    };
    let rights = app.read(|view| Rights::of(view, &thread))?;
    if rights.excludes(&panel.window) || panel.is_allowed && !rights.allows(&panel.window) {
        app.write(|tx| Ok(close(tx, thread.id)))?;
        refuse!(
            { "says": "window-taken-back", "name": process(&panel.window) },
            "{} may not be looked at any more.",
            process(&panel.window)
        );
    }
    in_background(move || {
        let shown = panel.show(app, &thread).inspect_err(|error| {
            let is_gone = matches!(error, Error::Because(_, data) if data["code"] == "gone");
            if is_gone && let Err(error) = app.write(|tx| Ok(close(tx, thread.id))) {
                log!("a window panel stays open: {error:?}");
            }
        })?;
        let size = picture::fitted(&shown.picture, width);
        let framed = Framed {
            id: format!("{:x}.{}.{quality}", shown.hash, size.width),
            window_id: asked.window_id,
            size,
            at: Time::now(),
            base64: None,
            unchanged: None,
        };
        if asked.previous.as_ref() == Some(&framed.id) {
            return Ok(Framed { unchanged: Some(true), ..framed });
        }
        let base64 = Some(picture::jpeg(&fit(shown.picture.clone(), width), quality)?);
        Ok(Framed { base64, ..framed })
    })
    .await
}

fn not_shown() -> Error {
    Error::Because(
        "The panel of this conversation does not show this window.".into(),
        json!({ "says": "panel-window" }),
    )
}

impl Panel {
    /// What the window shows now. Whoever looks waits for the one before, and may well see the same picture.
    fn show(self: &Arc<Self>, app: &'static App, thread: &Thread) -> Result<Arc<Shown>> {
        let mut held = self.look.lock();
        // Closed, or given another window, while this one waited.
        if !app.windows.panels.get(thread.id).is_some_and(|now| Arc::ptr_eq(&now, self)) {
            return Err(not_shown());
        }
        let now = Instant::now();
        if !held.as_ref().is_some_and(|look| now - look.sure < SURE) {
            let windows = host::windows::list().map_err(told)?;
            let Some(window) = windows.iter().find(|window| is_same(window, &self.window)) else {
                return Err(told(Trouble::Gone));
            };
            if window.is_minimized {
                return Err(told(Trouble::Minimized));
            }
        }
        let is_first = held.is_none();
        if is_first {
            let view = View::open(self.window.id).map_err(told)?;
            *held = Some(Look { view, used: now, sure: now, shown: None });
            self.let_go_later();
        }
        let look = held.as_mut().expect("just opened");
        look.used = now;
        if now - look.sure >= SURE {
            look.sure = now;
        }
        if let Some(shown) = look.shown.as_ref().filter(|shown| shown.at.elapsed() < SHARED) {
            return Ok(shown.clone());
        }
        let picture = capture::look(&mut look.view, &self.window)?;
        let mut hash = DefaultHasher::new();
        hash.write(picture.as_raw());
        let shown = Arc::new(Shown { picture, hash: hash.finish(), at: Instant::now() });
        look.shown = Some(shown.clone());
        drop(held);
        if is_first {
            self.say(app, thread.id, &shown.picture)?;
        }
        Ok(shown)
    }

    /// Nobody looks at a window without the conversation showing it.
    fn say(&self, app: &'static App, thread: ThreadId, picture: &RgbImage) -> Result<()> {
        log!("the panel shows window {} of {}", self.window.id, process(&self.window));
        let taken = capture::taken(CaptureKind::Stream, &self.window, picture::size(picture));
        let taken = Taken { thumbnail: Some(picture::thumbnail(picture.clone())?), ..taken };
        app.write(|tx| artifacts::say_now(tx, thread, &[Part::WindowCapture(taken)])).map(drop)
    }

    /// Lets go of the window once nobody has looked for a while.
    fn let_go_later(self: &Arc<Self>) {
        let panel = Arc::downgrade(self);
        host::task::spawn(async move {
            let mut left = HELD;
            loop {
                sleep(left).await;
                // The panel closed, and the window went with it.
                let Some(panel) = panel.upgrade() else { return };
                let mut held = panel.look.lock();
                left = held.as_ref().map_or(Duration::ZERO, |look| HELD.saturating_sub(look.used.elapsed()));
                if left.is_zero() {
                    *held = None;
                    return;
                }
            }
        });
    }
}
