//! The camera of a phone, which `page/window.html` opens to read the code of a machine, and what is behind a link of one.

use js_sys::Promise;
use rqrr::PreparedImage;
use wasm_bindgen::{closure::Closure, prelude::wasm_bindgen};
use wasm_bindgen_futures::{JsFuture, spawn_local};

#[wasm_bindgen]
extern "C" {
    /// Shows what the camera sees until it reads the link of a machine, and says it. Says `paste` when the person would
    /// rather paste one. `reads` finds a code in a picture in grey, where the browser cannot.
    #[wasm_bindgen(js_namespace = ["window", "boite"], js_name = scan)]
    fn sees(looks: &str, reads: &wasm_bindgen::JsValue) -> Promise;
    /// What was copied, if the browser gives it.
    #[wasm_bindgen(js_namespace = ["window", "boite"], js_name = copied)]
    fn board() -> Promise;
    /// Goes to the machine of a link, or says that it is none.
    #[wasm_bindgen(js_namespace = ["window", "boite"])]
    pub fn pairs(link: &str) -> bool;
}

/// Whether the camera reads the code of a machine here.
pub const SEES: bool = true;

/// Says what it read, or `paste`, or nothing when the person shut it.
pub fn scan(looks: &str, then: impl FnOnce(Option<String>) + 'static) {
    let reads = Closure::<dyn FnMut(Vec<u8>, usize, usize) -> Option<String>>::new(read);
    // The browser opens the camera while the press that asked for it is heard.
    let seen = sees(looks, reads.as_ref());
    spawn_local(async move {
        let went = JsFuture::from(seen).await.ok().and_then(|went| went.as_string());
        drop(reads);
        then(went);
    });
}

/// Gives what was copied, or nothing when the browser refuses.
pub fn copied(then: impl FnOnce(String) + 'static) {
    let given = board();
    spawn_local(async move {
        then(JsFuture::from(given).await.ok().and_then(|given| given.as_string()).unwrap_or_default());
    });
}

/// The code in a picture in grey, a byte for each point.
fn read(greys: Vec<u8>, wide: usize, high: usize) -> Option<String> {
    let mut seen = PreparedImage::prepare_from_greyscale(wide, high, |x, y| greys[y * wide + x]);
    seen.detect_grids().iter().find_map(|code| code.decode().ok()).map(|(_, said)| said)
}
