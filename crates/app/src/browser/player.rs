//! A sound of a conversation, or that of a film, which the browser reads and plays.

use super::{Heard, Shared, UNREAD, begins, loud};
use crate::shown::{Which, film::plays};
use egui::Context;
use js_sys::{Array, Uint8Array};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use web_sys::{Blob, HtmlAudioElement, HtmlMediaElement, Url};

/// What it says of itself that changes what is drawn.
const EVENTS: [&str; 8] = ["loadedmetadata", "timeupdate", "seeked", "play", "playing", "pause", "ended", "error"];

thread_local! {
    /// What the browser plays, with the number of its player.
    static SOUND: RefCell<Option<(u64, Plays)>> = const { RefCell::new(None) };
}

/// The one sound of the window. It is over when this goes.
pub struct Player {
    pub of: Which,
    number: u64,
    at: Shared,
}

/// Where the sound is.
enum Of {
    /// At an address of what is in memory.
    Address(String),
    Film(Rc<plays::Screen>),
}

struct Plays {
    sound: HtmlMediaElement,
    of: Of,
    /// It was heard: one that waits after that was told to, by the person or by their telephone.
    began: Rc<Cell<bool>>,
    hears: Closure<dyn FnMut()>,
}

impl Plays {
    fn new(ctx: &Context, (sound, of): (HtmlMediaElement, Of), number: u64, at: &Shared) -> Result<Self, JsValue> {
        let (volume, began) = (loud::volume(ctx), Rc::new(Cell::new(false)));
        let wears = move |sound: &HtmlMediaElement| {
            let gain = volume.gain();
            sound.set_volume(gain.into());
            // A telephone lets a page mute a sound, and no more.
            sound.set_muted(gain == 0.0);
        };
        wears(&sound);
        let (own, ctx, begins, at) = (sound.clone(), ctx.clone(), began.clone(), at.clone());
        let hears = Closure::<dyn FnMut()>::new(move || {
            wears(&own);
            let mut now = at.lock();
            // Another one may have begun.
            if now.number == number {
                now.is_on = !own.paused() && !own.ended() && own.error().is_none();
                now.second = if own.ended() { 0.0 } else { own.current_time() };
                now.lasts = Some(own.duration()).filter(|lasts| lasts.is_finite()).unwrap_or(now.lasts).max(now.second);
                now.trouble = own.error().map(|_| UNREAD);
                begins.set(begins.get() || now.is_on && now.second > 0.0);
            }
            drop(now);
            ctx.request_repaint();
        });
        for event in EVENTS {
            sound.add_event_listener_with_callback(event, hears.as_ref().unchecked_ref())?;
        }
        if let Of::Film(screen) = &of {
            screen.is_led.set(true);
        }
        let plays = Self { sound, of, began, hears };
        // One that the browser does not let begin says so by staying paused.
        let _ = plays.sound.play()?;
        Ok(plays)
    }
}

impl Drop for Plays {
    fn drop(&mut self) {
        for event in EVENTS {
            let _ = self.sound.remove_event_listener_with_callback(event, self.hears.as_ref().unchecked_ref());
        }
        let _ = self.sound.pause();
        match &self.of {
            Of::Address(address) => drop(Url::revoke_object_url(address)),
            Of::Film(screen) => screen.is_led.set(false),
        }
    }
}

/// What is in memory, from this second on.
fn sound(bytes: &[u8], from: f64) -> Result<(HtmlMediaElement, Of), JsValue> {
    let parts = Array::of1(&Uint8Array::from(bytes));
    let address = Url::create_object_url_with_blob(&Blob::new_with_u8_array_sequence(&parts)?)?;
    let sound = HtmlAudioElement::new_with_src(&address)?;
    sound.set_current_time(from);
    Ok((sound.into(), Of::Address(address)))
}

impl Player {
    /// Has it heard from this second on.
    pub fn new(ctx: &Context, of: Which, bytes: Vec<u8>, from: f64) -> Self {
        Self::begin(ctx, of, sound(&bytes, from).ok(), from)
    }

    /// The same for the sound of a film, which is open there already.
    pub fn film(ctx: &Context, of: Which, path: PathBuf, from: f64) -> Self {
        let screen = plays::screen(&path);
        Self::begin(ctx, of, screen.map(|screen| (screen.video.clone().into(), Of::Film(screen))), from)
    }

    fn begin(ctx: &Context, of: Which, source: Option<(HtmlMediaElement, Of)>, from: f64) -> Self {
        // The one before is silent before this one begins: they may be of the same film.
        drop(SOUND.take());
        let (number, at) = begins(ctx, of, from);
        let plays = source.and_then(|source| Plays::new(ctx, source, number, &at).ok());
        let mut now = at.lock();
        now.is_on = plays.as_ref().is_some_and(|plays| !plays.sound.paused());
        now.trouble = plays.is_none().then_some(UNREAD);
        drop(now);
        SOUND.set(plays.map(|plays| (number, plays)));
        Self { of, number, at }
    }

    /// Asks this of the sound, for as long as it is the one that is heard.
    fn asks<T>(&self, what: impl FnOnce(&Plays) -> T) -> Option<T> {
        SOUND.with_borrow(|sound| {
            sound.as_ref().filter(|(number, _)| *number == self.number).map(|(_, plays)| what(plays))
        })
    }

    /// Whether it still listens: it does not once its sound could not be read, or another one began.
    pub fn turn(&self) -> bool {
        let turns = |sound: &HtmlMediaElement| {
            if sound.paused() { sound.play().is_ok() } else { sound.pause().is_ok() }
        };
        self.asks(|plays| plays.sound.error().is_none() && turns(&plays.sound)).unwrap_or_default()
    }

    pub fn to(&self, second: f64) -> bool {
        let goes = |plays: &Plays| {
            plays.sound.set_current_time(second);
            plays.sound.error().is_none() && plays.sound.play().is_ok()
        };
        self.asks(goes).unwrap_or_default()
    }

    /// Where it is now.
    pub fn heard(&self) -> Heard {
        if self.at.lock().number != self.number {
            return Heard::Other;
        }
        let told = self.asks(|Plays { sound, began, .. }| {
            if sound.ended() || sound.error().is_some() || sound.paused() && !began.get() {
                Heard::Over { is_none: false }
            } else if sound.paused() {
                Heard::Other
            } else {
                let goes = !sound.seeking() && sound.ready_state() >= HtmlMediaElement::HAVE_FUTURE_DATA;
                Heard::Here(goes.then(|| sound.current_time()))
            }
        });
        told.unwrap_or(Heard::Over { is_none: true })
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let own = SOUND.with_borrow_mut(|sound| sound.take_if(|(number, _)| *number == self.number));
        drop(own);
    }
}
