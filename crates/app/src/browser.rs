//! What the window has in a browser in the place of a computer. Each file of `browser/` is the twin of the one that a
//! program has: the same names, for a page.

pub mod camera;
pub mod installing;
pub mod page;
pub mod pairing;
pub mod pasting;
mod push;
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

/// What was kept under this name.
pub fn kept(name: &str) -> Option<String> {
    storage()?.get_item(name).ok()?
}

/// Keeps it, or nothing any more.
pub fn keep(name: &str, value: Option<&str>) {
    if let Some(storage) = storage() {
        let _ = value.map_or_else(|| storage.remove_item(name), |value| storage.set_item(name, value));
    }
}

/// What lets this page in, once it was let in.
pub fn token() -> Option<String> {
    kept(TOKEN)
}

/// Has the system open an address.
pub fn follow(address: &str) {
    if let Some(window) = web_sys::window() {
        let _ = window.open_with_url_and_target(address, "_self");
    }
}

/// Whether the box of a message is drawn by the window, which then pastes in it as in any other field.
pub const BOX: bool = false;

#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    /// Whether the keyboard of a phone takes a part of the screen.
    #[wasm_bindgen(js_namespace = ["window", "boite"])]
    pub fn typed() -> bool;
    /// Puts the button that pastes there, or nowhere when it has no width.
    #[wasm_bindgen(js_namespace = ["window", "boite"])]
    pub fn pasting(x: f32, y: f32, wide: f32, tall: f32, name: &str);
    /// What a press on it gave, once: nothing of it when the browser refused.
    #[wasm_bindgen(js_namespace = ["window", "boite"])]
    pub fn pasted() -> Option<String>;
    /// Has the phone move a little under the finger, where a browser can.
    #[wasm_bindgen(js_namespace = ["window", "boite"])]
    pub fn taps();
    /// Holds the screen, or lets it go.
    #[wasm_bindgen(js_namespace = ["window", "boite"])]
    pub fn lights(wanted: bool);
    /// What became of it: `none` where a page cannot, `refused`, or nothing to say.
    #[wasm_bindgen(js_namespace = ["window", "boite"])]
    pub fn lit() -> String;
}

/// Whether a finger is what this page is touched with.
pub fn is_touched() -> bool {
    let asked = web_sys::window().and_then(|window| window.match_media("(pointer: coarse)").ok()?);
    asked.is_some_and(|asked| asked.matches())
}
