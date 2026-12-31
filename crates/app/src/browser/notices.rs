//! The notifications of a page: the worker of the browser shows them, and it is there after the page is closed too. What
//! `page/window.html` calls `boite` speaks to it, as a page of the web has to.

use super::Desk;
use crate::{
    app::{HOME, Shown},
    notices::{Errand, Heard, Hears},
    pages::Page,
};
use wasm_bindgen::{JsValue, closure::Closure, prelude::wasm_bindgen};

#[wasm_bindgen]
extern "C" {
    /// Has the worker show this, unless what wakes this device shows it already.
    #[wasm_bindgen(js_namespace = ["window", "boite"])]
    fn show(id: &str, title: &str, body: &str, thread: Option<String>, machine: Option<String>);
    #[wasm_bindgen(js_namespace = ["window", "boite"])]
    fn close(id: &str);
    #[wasm_bindgen(js_namespace = ["window", "boite"])]
    fn count(waits: u32);
    /// Calls this with the conversation of a notification that a person pressed, or none for one on the limits, and its
    /// machine when that is another one.
    #[wasm_bindgen(js_namespace = ["window", "boite"])]
    fn pressed(hears: &JsValue);
}

pub fn desk() -> Desk {
    Box::new(|errand, _| match errand {
        Errand::Show(notice) => {
            let thread = notice.to.1.thread().map(|thread| thread.to_string());
            show(&notice.id, &notice.title, &notice.body, thread, notice.machine);
        }
        Errand::Close(id) => close(&id),
        Errand::Count(waits) => count(u32::try_from(waits).unwrap_or(u32::MAX)),
        // What asks the person for it is a button of its own.
        Errand::Waits { .. } | Errand::Try => {}
    })
}

/// Hears from now on of what is pressed while this page is there.
pub fn begin(hears: Hears) {
    let hears = Closure::<dyn FnMut(_, _)>::new(move |thread: Option<String>, machine: Option<String>| {
        let to = match thread.map(|thread| thread.parse()) {
            Some(Ok(thread)) => Shown::Thread(thread),
            Some(Err(_)) => return,
            None => Shown::Settings(Page::Limits),
        };
        hears(machine.map_or(Heard::Pressed((HOME, to)), |machine| Heard::PressedOn(machine, to)));
    });
    pressed(hears.as_ref());
    // It lives as long as the page does.
    hears.forget();
}
