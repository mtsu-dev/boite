//! A film of a conversation, which the browser reads. Each of its pictures goes from there to the texture that shows
//! it, on the card that draws both.

use super::Head;
use eframe::{
    egui_glow::CallbackFn,
    glow::{self, HasContext},
};
use egui::{Color32, ColorImage, Context, PaintCallback, Rect, TextureId, Ui};
use js_sys::Function;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};
use wasm_bindgen::{JsCast, JsValue, closure::Closure, prelude::wasm_bindgen};
use web_sys::{HtmlMediaElement, HtmlVideoElement};

/// What it says of itself that changes what is drawn.
const EVENTS: [&str; 6] = ["loadedmetadata", "loadeddata", "seeked", "playing", "ended", "error"];
/// It is in the page, where no browser stops it, and nobody sees it there.
const UNSEEN: &str = "position:fixed;left:0;top:0;width:1px;height:1px;opacity:0;pointer-events:none";
/// From here on it has a picture of where it is.
const SEEN: u16 = HtmlMediaElement::HAVE_CURRENT_DATA;
/// A film is looked at so often when it says nothing itself, in seconds.
const PACE: f64 = 0.2;
const FRAME: f64 = 1.0 / 30.0;
/// It is where it is to be when it is no further than this from there.
const NEAR: f64 = 0.05;
/// One that goes by itself is put back where it is to be from here on.
const FAR: f64 = 0.5;

#[wasm_bindgen]
extern "C" {
    /// What some browsers do not have.
    #[wasm_bindgen(extends = HtmlVideoElement)]
    type Pictures;
    #[wasm_bindgen(method, catch, js_name = requestVideoFrameCallback)]
    fn next(this: &Pictures, does: &Function) -> Result<u32, JsValue>;
    #[wasm_bindgen(method, catch, js_name = cancelVideoFrameCallback)]
    fn forget(this: &Pictures, asked: u32) -> Result<(), JsValue>;
}

thread_local! {
    /// Those that are open, by their address: what draws and what is heard find them there.
    static OPEN: RefCell<HashMap<PathBuf, Rc<Screen>>> = RefCell::default();
}

pub struct Screen {
    pub video: HtmlVideoElement,
    /// Its sound has it play and wait.
    pub is_led: Cell<bool>,
    /// The picture it has is not drawn yet.
    is_new: Cell<bool>,
    /// The number of the next picture that it was asked to tell of.
    asked: Cell<Option<u32>>,
    hears: Closure<dyn FnMut()>,
    told: Closure<dyn FnMut()>,
}

pub fn screen(path: &Path) -> Option<Rc<Screen>> {
    OPEN.with_borrow(|open| open.get(path).cloned())
}

/// A film that is open. It is closed as this goes.
pub struct Plays {
    path: PathBuf,
    /// No texture was made for it yet.
    is_fresh: bool,
    second: f64,
}

/// What there is to show now.
#[derive(Default)]
pub struct Due {
    pub image: Option<ColorImage>,
    /// The second of the one after it.
    pub next: Option<f64>,
    pub is_over: bool,
    /// A browser leaves out by itself what it has no time for.
    pub late: f64,
}

fn made(path: &Path, from: f64) -> Result<HtmlVideoElement, JsValue> {
    let document = web_sys::window().and_then(|window| window.document()).ok_or(JsValue::NULL)?;
    let video: HtmlVideoElement = document.create_element("video")?.unchecked_into();
    for (name, value) in [("playsinline", ""), ("aria-hidden", "true"), ("tabindex", "-1"), ("style", UNSEEN)] {
        video.set_attribute(name, value)?;
    }
    video.set_preload("auto");
    video.set_src(&path.to_string_lossy());
    // Some have no picture until they were sent somewhere.
    video.set_current_time(from.max(0.001));
    document.body().ok_or(JsValue::NULL)?.append_child(&video)?;
    Ok(video)
}

impl Plays {
    /// Opens it. The browser reads it as large as it is.
    pub fn new(ctx: &Context, path: PathBuf, _: u32, from: f64) -> Self {
        let tells = |asked: bool| {
            let (path, wakes) = (path.clone(), ctx.clone());
            Closure::<dyn FnMut()>::new(move || {
                if let Some(own) = screen(&path) {
                    own.is_new.set(true);
                    own.asked.set(own.asked.get().filter(|_| !asked));
                }
                wakes.request_repaint();
            })
        };
        let (hears, told) = (tells(false), tells(true));
        if let Ok(video) = made(&path, from) {
            for event in EVENTS {
                let _ = video.add_event_listener_with_callback(event, hears.as_ref().unchecked_ref());
            }
            let (is_led, is_new, asked) = (Cell::new(false), Cell::new(false), Cell::new(None));
            let screen = Screen { video, is_led, is_new, asked, hears, told };
            OPEN.with_borrow_mut(|open| open.insert(path.clone(), Rc::new(screen)));
        }
        Self { path, is_fresh: true, second: from }
    }

    fn video(&self) -> Option<HtmlVideoElement> {
        screen(&self.path).map(|screen| screen.video.clone())
    }

    pub fn head(&self) -> Option<Head> {
        let video = self.video().filter(|video| video.ready_state() > 0 && video.video_width() > 0)?;
        let seconds = Some(video.duration()).filter(|lasts| lasts.is_finite()).unwrap_or_default();
        Some(Head { size: [video.video_width(), video.video_height()], seconds })
    }

    /// Why it cannot be read.
    pub fn why(&self) -> Option<String> {
        let Some(video) = self.video() else { return Some("This page can show no film.".into()) };
        if video.ready_state() > 0 {
            return (video.video_width() == 0).then(|| "There is no picture in it.".into());
        }
        let error = video.error()?;
        Some(error.message()).filter(|said| !said.is_empty()).or_else(|| Some(format!("Error {}", error.code())))
    }

    /// Its address is good for no more, or the network went away.
    pub fn is_lost(&self) -> bool {
        self.video().is_some_and(|video| video.ready_state() > 0 && video.error().is_some())
    }

    pub fn to(&mut self, second: f64) {
        self.second = second;
        self.video().into_iter().for_each(|video| video.set_current_time(second));
    }

    /// It is never read smaller than it is.
    pub const fn side(&self, _: u32, _: f64) {}

    /// Has it go as the clock does. Its pictures go to their texture by themselves.
    pub fn due(&mut self, second: f64) -> Due {
        let goes = second > std::mem::replace(&mut self.second, second);
        let Some(screen) = screen(&self.path) else { return Due::default() };
        let video = &screen.video;
        if !screen.is_led.get() && !video.seeking() && !video.ended() {
            if goes && video.paused() {
                // Nobody hears it, and a browser lets one that is mute go on.
                video.set_muted(true);
                let _ = video.play();
            } else if !goes && !video.paused() {
                let _ = video.pause();
            }
            if (video.current_time() - second).abs() > if goes { FAR } else { NEAR } {
                video.set_current_time(second);
            }
        }
        let mut next = PACE;
        if screen.asked.get().is_none() {
            let pictures: &Pictures = video.unchecked_ref();
            screen.asked.set(pictures.next(screen.told.as_ref().unchecked_ref()).ok());
            if screen.asked.get().is_none() {
                screen.is_new.set(true);
                next = FRAME;
            }
        }
        let is_there = video.ready_state() >= SEEN;
        let image = (is_there && std::mem::take(&mut self.is_fresh)).then(|| {
            screen.is_new.set(true);
            ColorImage::filled([1, 1], Color32::BLACK)
        });
        Due { image, next: Some(second + next), is_over: video.ended(), late: 0.0 }
    }

    /// Puts the picture that is seen now into its texture, before that is drawn.
    #[expect(unsafe_code, reason = "a card is told what to do only behind its C interface")]
    pub fn fills(&self, ui: &Ui, rect: Rect, texture: TextureId) {
        if !screen(&self.path).is_some_and(|screen| screen.is_new.get()) {
            return;
        }
        let path = self.path.clone();
        let fills = CallbackFn::new(move |_, painter| {
            let Some(screen) = screen(&path).filter(|screen| screen.video.ready_state() >= SEEN) else { return };
            let Some(texture) = painter.texture(texture) else { return };
            if screen.is_new.replace(false) {
                let (target, gl) = (glow::TEXTURE_2D, painter.gl());
                let (kept, given, each) = (glow::RGBA8 as i32, glow::RGBA, glow::UNSIGNED_BYTE);
                // SAFETY: the texture is one of this painter, which says so, and the film has a picture.
                unsafe {
                    gl.bind_texture(target, Some(texture));
                    gl.tex_image_2d_with_html_video(target, 0, kept, given, each, &screen.video);
                }
            }
        });
        ui.painter().add(PaintCallback { rect, callback: Arc::new(fills) });
    }
}

impl Drop for Plays {
    fn drop(&mut self) {
        let Some(screen) = OPEN.with_borrow_mut(|open| open.remove(&self.path)) else { return };
        let Screen { video, asked, hears, .. } = &*screen;
        for event in EVENTS {
            let _ = video.remove_event_listener_with_callback(event, hears.as_ref().unchecked_ref());
        }
        if let Some(asked) = asked.take() {
            let _ = video.unchecked_ref::<Pictures>().forget(asked);
        }
        let _ = video.pause();
        // What still comes of it stops.
        let _ = video.remove_attribute("src");
        video.load();
        video.remove();
    }
}
