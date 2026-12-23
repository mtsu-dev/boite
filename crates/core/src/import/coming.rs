//! The conversations that are on the list and whose words are still to come. Whoever asks for one has it brought in
//! before the others, and waits until it is here: it is never seen without what was said in it, and nothing begins in it.

use super::{came, next::OUTLINE};
use crate::{
    error::{Error, Result},
    store::Tx,
};
use api::ThreadId;
use parking_lot::{Condvar, Mutex};
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

const THREAD: &str = "thr_";
/// How many letters a conversation has in its name.
const NAME: usize = THREAD.len() + 20;

#[derive(Default)]
pub struct Coming {
    now: Mutex<Now>,
    /// Rung when something of it changes.
    bell: Condvar,
}

#[derive(Default)]
struct Now {
    left: HashSet<ThreadId>,
    /// The last is the first to come.
    order: Vec<ThreadId>,
    /// Somebody waits for these.
    wanted: Vec<ThreadId>,
    /// Those whose words are being written. One can have another come first.
    under_way: Vec<ThreadId>,
    /// How often it stopped, and why it last did.
    stops: (usize, String),
}

impl Coming {
    /// Has these come, in this order.
    pub(super) fn expect(&self, ids: Vec<ThreadId>) {
        let mut now = self.now.lock();
        now.left = ids.iter().copied().collect();
        now.order = ids;
        now.order.reverse();
    }

    pub(super) fn is_left(&self, id: ThreadId) -> bool {
        self.now.lock().left.contains(&id)
    }

    /// Waits for the conversations that a request names, wherever it does.
    pub fn wait(&self, request: &str) -> Result<()> {
        let mut now = self.now.lock();
        if now.left.is_empty() {
            return Ok(());
        }
        let names = request.match_indices(THREAD).filter_map(|(at, _)| request.get(at..at + NAME)?.parse().ok());
        let named = names.filter(|id| now.left.contains(id)).collect::<Vec<ThreadId>>();
        let stops = now.stops.0;
        now.wanted.extend(&named);
        self.bell.notify_all();
        while named.iter().any(|id| now.left.contains(id)) {
            if now.stops.0 != stops {
                return Err(Error::Unavailable(now.stops.1.clone()));
            }
            self.bell.wait(&mut now);
        }
        Ok(())
    }

    /// The next one to bring in.
    pub(super) fn next(&self) -> Option<ThreadId> {
        self.wanted().or_else(|| {
            let now = &mut *self.now.lock();
            std::iter::from_fn(|| now.order.pop()).find(|id| now.left.contains(id))
        })
    }

    /// One that somebody waits for.
    pub(super) fn wanted(&self) -> Option<ThreadId> {
        let now = &mut *self.now.lock();
        std::iter::from_fn(|| now.wanted.pop()).find(|id| now.left.contains(id) && !now.under_way.contains(id))
    }

    /// Whether it is to be brought in now: it is not here, and nobody is at it.
    pub(super) fn begin(&self, id: ThreadId) -> bool {
        let mut now = self.now.lock();
        let begins = now.left.contains(&id) && !now.under_way.contains(&id);
        if begins {
            now.under_way.push(id);
        }
        begins
    }

    pub(super) fn arrived(&self, id: ThreadId) {
        let mut now = self.now.lock();
        now.left.remove(&id);
        now.under_way.retain(|one| *one != id);
        self.bell.notify_all();
    }

    /// Nothing comes in now, for a reason that whoever waits is told. Waits until somebody else asks, or for `pause`.
    pub(super) fn stop(&self, id: ThreadId, why: String, pause: Duration) {
        let mut now = self.now.lock();
        now.under_way.clear();
        now.wanted.clear();
        // It may be this one alone that does not come in: the others go first.
        now.order.insert(0, id);
        now.stops = (now.stops.0 + 1, why);
        self.bell.notify_all();
        let until = Instant::now() + pause;
        while now.wanted.is_empty() && !self.bell.wait_until(&mut now, until).timed_out() {}
    }
}

/// Whether a conversation still waits for what was said in it. Not any more in the change that has the last of it.
pub fn is_coming(tx: &Tx, id: ThreadId) -> Result<bool> {
    Ok(tx.app.coming.is_left(id) && came(tx, id)? == Some(OUTLINE))
}
