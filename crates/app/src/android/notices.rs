//! The notifications of a phone while its window is there. Once Google brings them (`push.rs`) the window shows none
//! itself: there would be two of each.

use super::Desk;
use crate::{
    app::{HOME, Shown},
    browser::{
        java, push,
        sealed::{Shows, tag},
    },
    notices::{Errand, Heard, Hears},
    pages::Page,
};
use api::ThreadId;
use std::{
    collections::HashSet,
    sync::{Mutex, OnceLock},
};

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

/// Takes away what waited for an answer on this machine, but for what still does.
pub fn settles(core: &str, waiting: &HashSet<String>) {
    java::settles(core, &waiting.iter().map(String::as_str).collect::<Vec<_>>().join(" "));
}
