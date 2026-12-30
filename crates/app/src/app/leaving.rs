//! What a window writes down before it goes, whether a person closes it or something in it broke.

use super::{App, standing};
#[cfg(afar)]
use crate::over;
#[cfg(afar)]
use egui::Context;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use web_time::{Duration, Instant};

/// How long a core may take to say that it has the text, before the window goes. It waits as long for its own journal,
/// which another program may hold.
const WRITES: Duration = Duration::from_secs(5);
/// The same for one that is not there: it may come back just then, and nobody is held up for it.
const RETURNS: Duration = Duration::from_secs(1);

impl App {
    /// Does a part of a frame. When it breaks, what was being written is kept before the window goes.
    pub(super) fn guarded(&mut self, part: impl FnOnce(&mut Self)) {
        let Err(why) = catch_unwind(AssertUnwindSafe(|| part(self))) else { return };
        // What broke may break this too: the first reason is the one that counts.
        let _ = catch_unwind(AssertUnwindSafe(|| self.leave_written()));
        resume_unwind(why)
    }

    /// Has the disk and the cores keep all that was written here, up to the last letter.
    pub(super) fn leave_written(&mut self) {
        self.store.typed.leave();
        self.put_down();
        if self.sidebar.kept != self.written || self.unwritten.is_some() {
            self.remember();
        }
        let file = |app: &Self| standing::unsent(&app.folder, (app.hub.seat, &app.store.core));
        // A core may take longer than the window has, and each has its turn: the disk is first, for all of them.
        self.each(|app| {
            let file = file(app);
            app.composer.drafts.leave();
            app.composer.hold_last(&app.link, file);
            // They take it at the same time.
            app.composer.hands(&app.link, f64::MAX);
        });
        let until = Instant::now() + WRITES;
        self.each(|app| {
            // One that never answers leaves little to those after it.
            let left = until.saturating_duration_since(Instant::now()).max(RETURNS);
            let (file, wait) = (file(app), if app.store.connected { left } else { RETURNS });
            app.composer.leave_written(&app.link, app.store.connected, wait);
            app.composer.hold_last(&app.link, file);
        });
    }
}

/// A page is not told that it goes: its system ends it once nobody sees it, and nothing can be waited for then.
#[cfg(afar)]
impl App {
    /// Writes down all that was written here, now that the page may not be seen again.
    pub(crate) fn leaves(&mut self, ctx: &Context) {
        self.adds(ctx, over::taken());
        self.store.typed.leave();
        self.put_down();
        if self.sidebar.kept != self.written || self.unwritten.is_some() {
            self.remember();
        }
        self.each(|app| app.composer.drafts.leave());
        self.gives(ctx);
    }

    /// Puts what was written over a box where that is, whatever is in view since.
    pub(super) fn adds(&mut self, ctx: &Context, all: impl IntoIterator<Item = over::Left>) {
        let now = ctx.input(|input| input.time);
        for left in all {
            self.at(left.of.0, |app| app.composer.drafts.of(left.of.1).add(&left.had, &left.written, now));
        }
    }

    /// Gives each core what is due, and the page what that core has yet to say that it has. The clock of a page that is
    /// not drawn stands still: nothing waits for its time.
    pub(super) fn gives(&mut self, ctx: &Context) {
        self.each(|app| {
            app.composer.hands(&app.link, f64::MAX);
            let file = standing::unsent(&app.folder, (app.hub.seat, &app.store.core));
            // Android may end it as soon as this is over, and waits until then.
            if cfg!(target_os = "android") {
                app.composer.hold_last(&app.link, file);
            } else {
                app.composer.hold(ctx, f64::MAX, (&app.link, true), file);
            }
        });
    }
}
