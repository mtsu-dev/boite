//! What the window has on a phone in the place of a computer. It has no core there, as a page has none, and shares with
//! it all that comes from that: `browser/`. Each file here is the twin of the one with its name there.

pub mod camera;
mod change;
mod handed;
pub mod java;
mod keys;
pub mod page;
#[path = "../browser/pairing.rs"]
pub mod pairing;
#[path = "../browser/pasting.rs"]
pub mod pasting;
pub mod push;
pub mod reader;
#[path = "../browser/screen.rs"]
pub mod screen;
pub mod sealed;
#[path = "../browser/waking.rs"]
pub mod waking;
mod ways;

pub use handed::{Handed, Wants, Whole};
pub use java::{copied, copies, follow};
pub use keys::{asks, hears as laid, says};
pub use page::{downloads, keep_as as keep, kept, typed};
use ways::{ORIGIN, TOKEN};

use egui::Rect;
use std::sync::Mutex;

/// As `https://name:port`, or nothing before a link gave one.
pub fn origin() -> String {
    kept(ORIGIN).unwrap_or_default()
}

/// The same without how it is spoken to.
pub fn host() -> String {
    origin().split_once("://").map(|(_, host)| host.into()).unwrap_or_default()
}

/// What lets this phone in, once it was let in.
pub fn token() -> Option<String> {
    kept(TOKEN)
}

pub const fn is_touched() -> bool {
    true
}

/// The box of a message is a field as any other: the keyboard writes in all of them the same way.
pub const BOX: bool = true;

/// Where a press pastes, whatever is drawn there, and whether one came.
static PASTES: Mutex<(Rect, bool)> = Mutex::new((Rect::ZERO, false));

pub fn pasting(x: f32, y: f32, wide: f32, tall: f32, _: &str) {
    let place = Rect::from_min_size(egui::pos2(x, y), egui::vec2(wide, tall));
    if let Ok(mut pastes) = PASTES.lock() {
        pastes.0 = place;
    }
}

pub fn pasted() -> Option<String> {
    let came = PASTES.lock().is_ok_and(|mut pastes| std::mem::take(&mut pastes.1));
    came.then(copied)
}

static HANDED: Mutex<Handed> = Mutex::new(Handed::NONE);

/// What another app gave and that is in no box yet.
pub fn handed<T: Default>(does: impl FnOnce(&mut Handed) -> T) -> T {
    HANDED.lock().map(|mut handed| does(&mut handed)).unwrap_or_default()
}

pub fn lights(wanted: bool) {
    static SAID: Mutex<bool> = Mutex::new(false);
    if SAID.lock().is_ok_and(|mut said| std::mem::replace(&mut *said, wanted) != wanted) {
        java::lights(wanted);
    }
}

pub fn lit() -> String {
    String::new()
}
