//! The microphone of a phone or of a browser, which asks its person before it gives any sound. What `page/window.html`
//! calls `boite` reads it, as a page of the web has to.

use super::heard::{Piece, Trouble};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering::Relaxed},
};
use wasm_bindgen::{JsValue, closure::Closure, prelude::wasm_bindgen};

#[wasm_bindgen]
extern "C" {
    type Open;

    /// Opens the one of this name: `takes` has each piece and its rate, `fails` the name of what went wrong.
    #[wasm_bindgen(js_namespace = ["window", "boite"])]
    fn hear(name: &str, takes: &JsValue, fails: &JsValue) -> Open;
    #[wasm_bindgen(method)]
    fn stop(this: &Open);
}

/// One that is open. Its device closes when this goes.
pub struct Microphone {
    open: Open,
    _takes: Closure<dyn FnMut(Vec<f32>, u32)>,
    _fails: Closure<dyn FnMut(String)>,
}

impl Microphone {
    /// Opens the one of this name, or that of the system without a name. `hear` has each piece as it comes, or why
    /// there is none, and says whether it wants more.
    pub fn open(name: &str, tell: impl Fn(Result<Piece, Trouble>) -> bool + Send + Sync + 'static) -> Self {
        let tell = Arc::new(tell);
        let (deaf, enough) = (tell.clone(), AtomicBool::new(false));
        let takes = Closure::<dyn FnMut(Vec<f32>, u32)>::new(move |samples, rate| {
            if !enough.load(Relaxed) && !tell(Ok(Piece { rate, samples })) {
                enough.store(true, Relaxed);
            }
        });
        let fails = Closure::<dyn FnMut(String)>::new(move |why: String| {
            deaf(Err(trouble(&why)));
        });
        Self { open: hear(name, takes.as_ref(), fails.as_ref()), _takes: takes, _fails: fails }
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        // Nothing is said to what goes with this.
        self.open.stop();
    }
}

/// What the browser says went wrong, by its own name for it.
fn trouble(why: &str) -> Trouble {
    match why {
        "Open" => Trouble::Open,
        "Unplugged" => Trouble::Unplugged,
        "NotAllowedError" | "SecurityError" => Trouble::Denied,
        "NotFoundError" => Trouble::Missing,
        "NotReadableError" => Trouble::Held,
        "OverconstrainedError" => Trouble::Away,
        _ => Trouble::Failed,
    }
}

/// None to choose from: the phone has the one it speaks with, and a browser lets its person choose there.
pub const fn names() -> Vec<String> {
    Vec::new()
}
