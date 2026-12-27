//! Which conversation a person has in front of them, for the core: it holds back for a while what a phone would say of
//! it, and leaves its agent warm. It believes it for some seconds only, so it is said again from a thread of its own,
//! which wakes nothing here.

use crate::link::Link;
use api::{
    ThreadId,
    devices::{Focus, FocusParams},
};
use egui::Context;
use std::{
    collections::HashSet,
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    thread,
    time::{Duration, Instant},
};

const AGAIN: Duration = Duration::from_secs(10);
/// A person who did nothing for this long may have left.
const GONE: Duration = Duration::from_secs(45);
/// How often it is said that they still use the window, besides.
const USED: Duration = Duration::from_secs(5);
/// The core takes no longer a list of what is written and not sent.
const MOST: usize = 256;

#[derive(Default)]
pub struct Looks {
    tell: Option<Sender<Look>>,
    last: Look,
}

#[derive(Clone, Default)]
struct Look {
    thread: Option<ThreadId>,
    /// Whether the window has the keyboard.
    there: bool,
    unsent: HashSet<ThreadId>,
    /// When the person last did something in it.
    used: Option<Instant>,
}

impl Looks {
    /// Says what is in front, when that changed or was used again.
    pub fn tend(
        &mut self,
        ctx: &Context,
        link: &Link,
        there: bool,
        thread: Option<ThreadId>,
        unsent: &HashSet<ThreadId>,
    ) {
        let there = there && thread.is_some();
        let used = there && ctx.input(|input| !input.events.is_empty());
        let same = self.tell.is_some() && (self.last.thread, self.last.there) == (thread, there);
        let rests = !used || self.last.used.is_some_and(|last| last.elapsed() < USED);
        if same && rests && self.last.unsent == *unsent {
            return;
        }
        let used = if used { Some(Instant::now()) } else { self.last.used };
        self.last = Look { thread, there, unsent: unsent.clone(), used };
        let tell = self.tell.get_or_insert_with(|| {
            let (tell, looks) = channel();
            let say = link.teller::<Focus>();
            // Without it the core only knows less.
            let _ = thread::Builder::new().name("looks".into()).spawn(move || run(&looks, say));
            tell
        });
        let _ = tell.send(self.last.clone());
    }

    /// The core is new, or was away.
    pub fn again(&mut self) {
        if let Some(tell) = &self.tell {
            let _ = tell.send(self.last.clone());
        }
    }
}

/// Until the window goes.
fn run(looks: &Receiver<Look>, say: impl Fn(FocusParams)) {
    let mut now: Option<Look> = None;
    loop {
        let is_here = |look: &Look| look.there && look.used.is_none_or(|used| used.elapsed() < GONE);
        let next = if now.as_ref().is_some_and(is_here) {
            looks.recv_timeout(AGAIN)
        } else {
            looks.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match next {
            Ok(look) => now = Some(look),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        now.iter().for_each(|look| say(params(look)));
    }
}

fn params(look: &Look) -> FocusParams {
    let all = look.unsent.len() > MOST;
    FocusParams {
        thread_id: look.thread,
        attentive: look.there,
        idle_ms: look.used.map(|used| used.elapsed().as_millis() as f64),
        protected_thread_ids: if all { Vec::new() } else { look.unsent.iter().map(ToString::to_string).collect() },
        protect_all_threads: all,
    }
}
