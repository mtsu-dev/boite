//! What the window has in a browser in the place of a computer. Each file of `browser/` is the twin of the one that a
//! program has: the same names, for a page.

pub mod installing;
pub mod page;
pub mod pairing;
pub mod pasting;
mod reader;
pub mod screen;
pub mod waking;

use web_sys::{Location, Storage};

const TOKEN: &str = "boite.window.token";

fn location() -> Option<Location> {
    web_sys::window().map(|window| window.location())
}

/// The core that served this page, as `https://name:port`.
pub fn origin() -> String {
    location().and_then(|location| location.origin().ok()).unwrap_or_default()
}

/// The same without how it is spoken to.
pub fn host() -> String {
    location().and_then(|location| location.host().ok()).unwrap_or_default()
}

/// What the browser keeps for this page.
pub fn storage() -> Option<Storage> {
    web_sys::window()?.local_storage().ok()?
}

/// What lets this page in, once it was let in.
pub fn token() -> Option<String> {
    storage()?.get_item(TOKEN).ok()?
}

#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    /// Whether the keyboard of a phone takes a part of the screen.
    #[wasm_bindgen(js_namespace = ["window", "boite"])]
    pub fn typed() -> bool;
}

/// Whether a finger is what this page is touched with.
pub fn is_touched() -> bool {
    let asked = web_sys::window().and_then(|window| window.match_media("(pointer: coarse)").ok()?);
    asked.is_some_and(|asked| asked.matches())
}
