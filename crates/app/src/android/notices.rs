//! The notifications of a phone while its window is there. Once Google brings them (`push.rs`) the window shows none
//! itself: there would be two of each.

use super::Desk;
use crate::{
    app::{HOME, Shown},
    browser::{
        java, page, push,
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
        Errand::Waits { core, all } => java::settles(&core, Some(&all.join(" "))),
        // The person is asked by a switch of its own, and what waits is counted by the phone.
        Errand::Show(_) | Errand::Count(_) | Errand::Try => {}
    })
}

/// Hears from now on of what is pressed, beginning with what was since the window looked.
pub fn begin(hears: Hears) {
    let first = FIRST.lock().ok().and_then(|mut first| {
        let _ = HEARS.set(hears);
        first.take()
    });
    if let Some((core, to)) = first {
        goes(core, to);
    }
}

/// Leads there once somebody hears of it.
fn goes(core: Option<String>, to: Shown) {
    let Ok(mut first) = FIRST.lock() else { return };
    let Some(hears) = HEARS.get() else {
        *first = Some((core, to));
        return;
    };
    drop(first);
    hears(match core {
        Some(core) => Heard::PressedOn(core, to),
        None => Heard::Pressed((HOME, to)),
    });
}

/// Hears that the one with this name was pressed, on this conversation if there is one.
pub fn leads(thread: Option<String>, core: Option<String>, tag: Option<String>) {
    // Any app can say this, and the name goes into a path.
    if core.as_ref().is_some_and(|core| !far::is_name(core)) {
        return;
    }
    let to = match thread.map(|thread| thread.parse()) {
        Some(Ok(thread)) => Shown::Thread(thread),
        Some(Err(_)) => return,
        None if tag.as_deref() == Some("test") => Shown::Settings(Page::Notices),
        None => Shown::Settings(Page::Limits),
    };
    goes(core, to);
}

pub fn pressed() -> Option<(Option<String>, Shown)> {
    FIRST.lock().ok()?.take()
}

static SEEN: Mutex<Option<ThreadId>> = Mutex::new(None);

/// Whether this one came just after its conversation was in front of the person, before the core heard that it is.
pub fn is_read(shows: &Shows) -> bool {
    let thread = shows.thread.as_ref().filter(|_| !shows.calls && !page::is_hidden());
    thread.is_some_and(|thread| SEEN.lock().is_ok_and(|seen| seen.is_some_and(|seen| seen.to_string() == *thread)))
}

/// The phone is of another machine than before: all that the one before told goes away.
pub fn leaves() {
    java::settles("", None);
}

/// Takes away what led to the conversation that the person has in front of them.
pub fn sees(thread: Option<ThreadId>) {
    let Ok(mut seen) = SEEN.lock() else { return };
    if std::mem::replace(&mut *seen, thread) != thread
        && let Some(thread) = thread
    {
        java::seen(&thread.to_string());
    }
}
