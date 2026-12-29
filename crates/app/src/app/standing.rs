//! What the window knows of a machine that is away, or has yet to answer: its list, the conversations read last, and what
//! was written there and not sent.

use super::{App, HOME, Seat, Shown};
use crate::{
    composer::Composer,
    desk::far,
    drafts::Drafts,
    kept::{copy::Copy, talks},
    link::Link,
    store::{Change, News},
    vault,
};
use api::ThreadId;
use egui::Context;
use std::path::{Path, PathBuf};

/// What was written and not sent.
const UNSENT: &str = "unsent.json";

/// Where what is known of a machine is kept. This computer has nothing of its own core there.
pub(super) fn folder(home: &Path, (seat, core): (Seat, &str)) -> Option<PathBuf> {
    far::folder(home, if seat == HOME { vault::OWN? } else { core })
}

/// Where what was written there and not sent is. The core of this computer ends too, and what waited for it stays.
pub(super) fn unsent(home: &Path, (seat, core): (Seat, &str)) -> Option<PathBuf> {
    Some(far::folder(home, if seat == HOME { "home" } else { core })?.join(UNSENT))
}

/// Reads its list, and what was written there.
pub(super) fn recall(link: &Link, home: &Path, of: (Seat, &str), drafts: &Drafts) {
    if let Some(from) = folder(home, of) {
        link.later(move || async move {
            Copy::read(&from).await.map_or(News::Inside, |copy| Change::Copy(copy.into()).into())
        });
    }
    let Some(file) = unsent(home, of) else { return };
    let left = drafts.left();
    link.later(move || async move {
        let held = left.read(&file).await;
        if held.is_empty() { News::Inside } else { News::Held(held) }
    });
}

impl Composer {
    /// Writes down here what the core has yet to hear of.
    pub(super) fn hold(&mut self, ctx: &Context, now: f64, (link, is_away): (&Link, bool), file: Option<PathBuf>) {
        let Some(file) = file else { return };
        match self.drafts.holds(now, is_away) {
            // One that did not go through wakes the window, which has it done again.
            Ok(keep) => {
                link.later(move || async move { if keep.write(&file).await { News::Inside } else { News::Done } })
            }
            Err(Some(seconds)) => ctx.request_repaint_after_secs(seconds as f32),
            Err(None) => {}
        }
    }

    /// The same as the window goes, which waits for the disk. A core that is there may not have answered in time.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn hold_last(&mut self, file: Option<PathBuf>) {
        if let (Some(file), Ok(keep)) = (file, self.drafts.holds(f64::MAX, true))
            && let Ok(runtime) = tokio::runtime::Builder::new_current_thread().build()
        {
            runtime.block_on(keep.write(&file));
        }
    }
}

impl App {
    /// Where what is known of the machine in front is kept.
    pub(super) fn front(&self) -> Option<PathBuf> {
        folder(&self.folder, (self.hub.seat, &self.store.core))
    }

    /// Shows a conversation as it was, until the core says what it is.
    pub(super) fn recall_thread(&self, thread: ThreadId) {
        let is_open = self.store.open.as_ref().is_some_and(|open| open.thread == thread);
        if let Some(folder) = self.front().filter(|_| vault::TALKS && !is_open) {
            let read = move || async move { talks::read(&folder, thread).await };
            self.link
                .later(move || async move { read().await.map_or(News::Inside, |open| News::Stood(Box::new(open))) });
        }
    }

    pub(super) fn stood_open(&mut self, open: Box<crate::store::Conversation>) {
        let is_late = self.store.open.as_ref().is_some_and(|known| known.thread == open.thread);
        if self.shown == Shown::Thread(open.thread) && !is_late {
            self.store.open(*open);
            self.timeline.reopened();
        }
    }

    /// Writes down what the machine in front said, and what it has yet to hear of.
    pub(super) fn keep_front(&mut self, ctx: &Context) {
        if let Some(folder) = self.front() {
            self.store.copies(ctx, &self.link, || Some(folder.clone()));
            self.store.talks(ctx, &self.link, || Some(folder.clone()));
        }
        let now = ctx.input(|input| input.time);
        let file = unsent(&self.folder, (self.hub.seat, &self.store.core));
        self.composer.hold(ctx, now, (&self.link, !self.store.connected), file);
    }
}
