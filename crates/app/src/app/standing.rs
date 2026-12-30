//! What the window knows of a machine that is away, or has yet to answer: its list, the conversations read last, and what
//! was written there and not sent.

use super::{App, HOME, Seat, Shown};
#[cfg(target_os = "android")]
use crate::browser;
use crate::{
    composer::Composer,
    desk::far,
    drafts::Drafts,
    kept::{copy::Copy, talks},
    link::Link,
    pictures,
    store::{Change, News},
    vault,
};
use api::ThreadId;
use egui::Context;
use std::path::{Path, PathBuf};
#[cfg(not(target_arch = "wasm32"))]
use std::{sync::mpsc, thread, time::Duration};

/// How long a disk may take as the window goes. Android ends one that has it wait for five seconds.
#[cfg(not(target_arch = "wasm32"))]
const DISK: Duration = Duration::from_secs(if cfg!(target_os = "android") { 2 } else { 20 });
/// What was written and not sent.
const UNSENT: &str = "unsent.json";
/// The same in the app of before, for this computer beside the rest and for another one in its folder.
const OLD: &str = "window-unsaved.json";

/// Where what is known of a machine is kept. This computer has nothing of its own core there.
pub(super) fn folder(home: &Path, of: (Seat, &str)) -> Option<PathBuf> {
    (of.0 != HOME || vault::OWN.is_some()).then(|| place(home, of))?
}

fn place(home: &Path, (seat, core): (Seat, &str)) -> Option<PathBuf> {
    let own = Some(own(home)).filter(|own| seat == HOME && own != home);
    own.or_else(|| far::folder(home, if seat == HOME { "home" } else { core }))
}

/// Which folder has what is of the machine that this window is of. A phone may go to another machine, which is to have
/// neither the list of the one before nor what was written for it.
pub(super) fn own(home: &Path) -> PathBuf {
    #[cfg(target_os = "android")]
    if let Some(folder) = browser::kept(far::CORE).and_then(|core| far::folder(home, &core)) {
        return folder;
    }
    home.into()
}

/// Where what was written there and not sent is. The core of this computer ends too, and what waited for it stays.
pub(super) fn unsent(home: &Path, of: (Seat, &str)) -> Option<PathBuf> {
    Some(place(home, of)?.join(UNSENT))
}

/// Reads its list, and what was written there.
pub(super) fn recall(link: &Link, home: &Path, of: (Seat, &str), drafts: &Drafts) {
    if let Some(from) = folder(home, of) {
        link.later(move || async move {
            Copy::read(&from).await.map_or(News::Inside, |copy| Change::Copy(copy.into()).into())
        });
    }
    let Some(file) = unsent(home, of) else { return };
    reads(link, file, of.0, home, drafts);
}

/// Reads what was written there and not sent.
fn reads(link: &Link, file: PathBuf, seat: Seat, home: &Path, drafts: &Drafts) {
    let old = if seat == HOME { home.join(OLD) } else { file.with_file_name(OLD) };
    let left = drafts.left();
    link.later(move || async move {
        let held = left.read(&file, Some(&old)).await;
        News::Held(file, held)
    });
}

impl Composer {
    /// Writes down here what the core has yet to hear of.
    pub(super) fn hold(&mut self, ctx: &Context, now: f64, (link, is_away): (&Link, bool), file: Option<PathBuf>) {
        let Some(file) = file else { return };
        match self.drafts.holds(now, is_away) {
            // One that did not go through wakes the window, which has it done again. What nobody sees waits to be woken.
            Ok(keep) => link.later(move || async move {
                if keep.write(&file).await || now == f64::MAX { News::Inside } else { News::Done }
            }),
            Err(Some(seconds)) => ctx.request_repaint_after_secs(seconds as f32),
            Err(None) => {}
        }
    }

    /// The same as the window goes, or lets go of a machine. A program waits for the disk.
    pub(super) fn hold_last(&mut self, link: &Link, file: Option<PathBuf>) {
        self.drafts.writes_again();
        let (Some(file), Ok(keep)) = (file, self.drafts.holds(f64::MAX, true)) else { return };
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = link;
            let (says, is_over) = mpsc::channel();
            thread::spawn(move || {
                if let Ok(runtime) = tokio::runtime::Builder::new_current_thread().build() {
                    runtime.block_on(keep.write(&file));
                }
                let _ = says.send(());
            });
            // One that never answers, as a folder of the network that is gone, does not hold the window for ever.
            let _ = is_over.recv_timeout(DISK);
        }
        #[cfg(target_arch = "wasm32")]
        link.later(move || async move {
            keep.write(&file).await;
            News::Inside
        });
    }
}

#[cfg(target_os = "android")]
impl App {
    /// The machine that the phone is of answered. What was written for another one stays in the folder of that one, for
    /// when the phone is of it again, and what waited there for this one is taken up.
    pub(super) fn is_of(&mut self) {
        let before = browser::kept(far::CORE);
        if self.hub.seat != HOME || before.as_ref() == Some(&self.store.core) {
            return;
        }
        self.composer.drafts.leave();
        self.composer.hold_last(&self.link, unsent(&self.folder, (HOME, "")));
        browser::keep(far::CORE, Some(&self.store.core));
        self.composer.drafts.begins_elsewhere(&own(&self.folder));
        if before.is_some() {
            // What was in view is not on this machine, nor is anything in the list.
            self.store.begins_elsewhere();
            // What the one before did not answer is among what was written for it, and not to be asked here.
            self.early.clear();
            self.cut.clear();
            self.stays.clear();
            self.shown = Shown::Nothing;
            self.sidebar.lists(true);
        }
        let Some(now) = unsent(&self.folder, (HOME, "")) else { return };
        reads(&self.link, now, HOME, &self.folder, &self.composer.drafts);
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

    pub(super) fn stood_open(&mut self, ctx: &Context, mut open: Box<crate::store::Conversation>) {
        let is_known = self.store.open.as_ref().is_some_and(|known| known.thread == open.thread);
        let is_late = is_known || self.timeline.refused.as_ref().is_some_and(|(refused, _)| *refused == open.thread);
        if self.shown == Shown::Thread(open.thread) && !is_late {
            open.shapes = pictures::sizes(ctx);
            // Nobody says what the other prompts are.
            open.prompts = (!self.store.connected).then(Vec::new);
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
        self.hold_front(ctx);
    }

    /// Writes down what it has yet to hear of.
    pub(super) fn hold_front(&mut self, ctx: &Context) {
        let now = self.composer.now(ctx);
        let file = unsent(&self.folder, (self.hub.seat, &self.store.core));
        self.composer.hold(ctx, now, (&self.link, !self.store.connected), file);
    }
}
