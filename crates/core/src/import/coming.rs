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
    /// Something goes on in these once they are here.
    awaited: HashSet<ThreadId>,
    /// Somebody waits for these.
    wanted: Vec<ThreadId>,
    /// Those whose words are being written. One can have another come first.
    under_way: Vec<ThreadId>,
    /// How often it stopped, and why it last did.
    stops: (usize, String),
    /// Nobody brings in what is left.
    is_over: bool,
}

/// Lasts as long as somebody brings them in. Whatever ends that, nobody waits for ever.
pub(super) struct Bringing<'a>(&'a Coming);

impl Drop for Bringing<'_> {
    fn drop(&mut self) {
        let mut now = self.0.now.lock();
        now.is_over = true;
        now.stops.1 = "What was said before in this conversation could not come in. Start Boite again to go on.".into();
        self.0.bell.notify_all();
    }
}

impl Coming {
    /// Has these come, in this order. Something goes on in those of `awaited`.
    pub(super) fn expect(&self, ids: Vec<ThreadId>, awaited: HashSet<ThreadId>) {
        let mut now = self.now.lock();
        now.left = ids.iter().copied().collect();
        (now.order, now.awaited) = (ids, awaited);
        now.order.reverse();
    }

    pub(super) fn begins(&self) -> Bringing<'_> {
        Bringing(self)
    }

    /// Whether all of them are here.
    pub fn is_empty(&self) -> bool {
        self.now.lock().left.is_empty()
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
            if now.is_over || now.stops.0 != stops {
                return Err(Error::Unavailable(now.stops.1.clone()));
            }
            self.bell.wait(&mut now);
        }
        Ok(())
    }

    /// The next one to bring in: of `all`, or only of those that somebody or something waits for.
    pub(super) fn next(&self, all: bool) -> Option<ThreadId> {
        self.wanted().or_else(|| {
            let Now { left, order, awaited, .. } = &mut *self.now.lock();
            order.retain(|id| left.contains(id));
            let next = order.iter().rposition(|id| all || awaited.contains(id))?;
            Some(order.remove(next))
        })
    }

    /// Has this one come before the others.
    fn want(&self, id: ThreadId) {
        self.now.lock().wanted.push(id);
        self.bell.notify_all();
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

    /// Nothing comes in now, for a reason that whoever waits is told.
    pub(super) fn stop(&self, id: ThreadId, why: String) {
        let mut now = self.now.lock();
        now.under_way.clear();
        now.wanted.clear();
        // It may be this one alone that does not come in: the others go first.
        now.order.insert(0, id);
        now.stops = (now.stops.0 + 1, why);
        self.bell.notify_all();
    }

    /// Waits until somebody asks for one, or for `pause`.
    pub(super) fn rest(&self, pause: Duration) {
        let mut now = self.now.lock();
        let until = Instant::now() + pause;
        while now.wanted.is_empty() && !self.bell.wait_until(&mut now, until).timed_out() {}
    }
}

/// Whether a conversation still waits for what was said in it. Not any more in the change that has the last of it.
pub fn is_coming(tx: &Tx, id: ThreadId) -> Result<bool> {
    Ok(tx.app.coming.is_left(id) && came(tx, id)? == Some(OUTLINE))
}

/// The same for what is to begin there: it has the conversation come before the others, and begins once it is here.
pub fn holds(tx: &mut Tx, id: ThreadId) -> Result<bool> {
    let holds = is_coming(tx, id)?;
    if holds {
        tx.then(move |app| app.coming.want(id));
    }
    Ok(holds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_waits_for_what_nobody_brings() {
        let [first, last] = [1, 2].map(|number| format!("thr_{number:020}").parse::<ThreadId>().unwrap());
        let coming = Coming::default();
        coming.expect(vec![first, last], [last].into());
        let bringing = coming.begins();
        assert_eq!((coming.next(false), coming.next(false)), (Some(last), None), "only what something waits for");
        coming.arrived(last);
        coming.wait(&format!(r#"{{"threadId":"{last}"}}"#)).unwrap();
        drop(bringing);
        let refused = coming.wait(&format!(r#"{{"threadId":"{first}"}}"#)).unwrap_err();
        assert!(refused.problem().message.contains("Start Boite again"));
    }
}
