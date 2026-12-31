//! The notifications of a phone while its window is there. Once Google brings them (`push.rs`) the window shows none
//! itself: there would be two of each.

use super::Desk;
use crate::{
    app::{HOME, Shown},
    browser::{
        java, push,
        sealed::{Shows, tag},
    },
    desk::far,
    notices::{Errand, Heard, Hears},
    pages::Page,
};
use api::ThreadId;
use std::sync::{Mutex, OnceLock};

static HEARS: OnceLock<Hears> = OnceLock::new();
/// The one that opened the window, with the machine that it is of.
static FIRST: Mutex<Option<(Option<String>, Shown)>> = Mutex::new(None);

pub fn desk() -> Desk {
    Box::new(|errand, _| match errand {
        Errand::Show(notice) if !push::is_on() => {
            let thread = notice.to.1.thread().map(|thread| thread.to_string());
            java::shows(&Shows {
                tag: tag(&notice.id, thread.as_deref()),
                calls: notice.id.starts_with("request-"),
                title: notice.title,
                body: notice.body,
                thread,
                core: notice.machine,
            });
        }
        Errand::Close(id) => java::hides(&id),
        // What came while the window was closed may have an answer by now.
        Errand::Waits { core, all } => java::settles(&core, &all.join(" ")),
        // The person is asked by a switch of its own, and what waits is counted by the phone.
        Errand::Show(_) | Errand::Count(_) | Errand::Try => {}
    })
}

/// Hears from now on of what is pressed.
pub fn begin(hears: Hears) {
    let _ = HEARS.set(hears);
}

/// Hears that one was pressed, on this conversation or on the limits.
pub fn leads(thread: Option<String>, core: Option<String>) {
    // Any app can say this, and the name goes into a path.
    if core.as_ref().is_some_and(|core| !far::is_name(core)) {
        return;
    }
    let to = match thread.map(|thread| thread.parse()) {
        Some(Ok(thread)) => Shown::Thread(thread),
        Some(Err(_)) => return,
        None => Shown::Settings(Page::Limits),
    };
    match (HEARS.get(), core) {
        (Some(hears), Some(core)) => hears(Heard::PressedOn(core, to)),
        (Some(hears), None) => hears(Heard::Pressed((HOME, to))),
        (None, core) => {
            if let Ok(mut first) = FIRST.lock() {
                *first = Some((core, to));
            }
        }
    }
}

pub fn pressed() -> Option<(Option<String>, Shown)> {
    FIRST.lock().ok()?.take()
}

/// Takes away what led to the conversation that the person has in front of them.
pub fn sees(thread: Option<ThreadId>) {
    static SEEN: Mutex<Option<ThreadId>> = Mutex::new(None);
    let Ok(mut seen) = SEEN.lock() else { return };
    if std::mem::replace(&mut *seen, thread) != thread
        && let Some(thread) = thread
    {
        java::seen(&thread.to_string());
    }
}
