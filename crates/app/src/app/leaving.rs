//! What a window writes down before it goes, whether a person closes it or something in it broke.

use super::App;
use std::{
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    time::{Duration, Instant},
};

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
        let now = Instant::now();
        self.each(|app| {
            let wait = if app.store.connected { WRITES } else { RETURNS };
            app.composer.leave_written(&app.link, now + wait);
        });
    }
}
