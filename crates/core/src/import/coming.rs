//! The conversations that are on the list and whose words are still to come. Whoever asks for one has it brought in
//! before the others, and waits until it is here: it is never seen without what was said in it, and nothing begins in it.
//! Those [in the trash](super::trash) come only when somebody asks.

use super::{
    marks::{ASLEEP, came},
    notice::Notice,
};
use crate::{
    error::{Error, Result},
    store::Tx,
};
use api::{ThreadId, announcements::Announcement};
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
    /// These come only when somebody asks for them.
    asleep: HashSet<ThreadId>,
    /// Somebody waits for these.
    wanted: Vec<ThreadId>,
    /// Those whose words are being written. One can have another come first.
    under_way: Vec<ThreadId>,
    /// How often it stopped, and why it last did.
    stops: (usize, String),
    /// Nobody brings in what is left.
    is_over: bool,
    /// What a person is told of all this.
    notice: Option<Notice>,
}

/// Lasts as long as somebody brings them in. Whatever ends that, nobody waits for ever.
pub(super) struct Bringing<'a>(&'a Coming);

impl Drop for Bringing<'_> {
    fn drop(&mut self) {
        let mut now = self.0.now.lock();
        (now.is_over, now.notice) = (true, None);
        now.stops.1 = "What was said before in this conversation could not come in. Start Boite again to go on.".into();
        self.0.bell.notify_all();
    }
}

impl Now {
    fn lacks(&self, id: ThreadId) -> bool {
        self.left.contains(&id) || self.asleep.contains(&id)
    }
}

impl Coming {
    /// Has these come, in this order. Something goes on in those of `awaited`, and those `asleep` wait to be asked for.
    pub(super) fn expect(&self, ids: Vec<ThreadId>, awaited: HashSet<ThreadId>, asleep: HashSet<ThreadId>) {
        let mut now = self.now.lock();
        now.left = ids.iter().copied().collect();
        (now.order, now.awaited, now.asleep) = (ids, awaited, asleep);
        now.order.reverse();
    }

    pub(super) fn begins(&self) -> Bringing<'_> {
        Bringing(self)
    }

    /// Whether all of them are here, but for the words of those in the trash.
    pub fn is_empty(&self) -> bool {
        self.now.lock().left.is_empty()
    }

    /// Whether this is news.
    pub(super) fn say(&self, notice: Option<Notice>) -> bool {
        let mut now = self.now.lock();
        let is_news = match (&now.notice, &notice) {
            (Some(before), Some(notice)) => !notice.is_like(before),
            (before, notice) => before.is_some() != notice.is_some(),
        };
        if is_news {
            now.notice = notice;
        }
        is_news
    }

    /// What this core has to say beside what the team has.
    pub fn notice(&self) -> Option<Announcement> {
        self.now.lock().notice.as_ref().map(Notice::announcement)
    }

    /// How many come only when somebody asks.
    pub(super) fn asleep(&self) -> usize {
        self.now.lock().asleep.len()
    }

    /// Whether a conversation is without its words.
    pub(super) fn is_left(&self, id: ThreadId) -> bool {
        self.now.lock().lacks(id)
    }

    /// Waits for the conversations that a request names, wherever it does.
    pub fn wait(&self, request: &str) -> Result<()> {
        let mut now = self.now.lock();
        if now.left.is_empty() && now.asleep.is_empty() {
            return Ok(());
        }
        let names = request.match_indices(THREAD).filter_map(|(at, _)| request.get(at..at + NAME)?.parse().ok());
        let named = names.filter(|id| now.lacks(*id)).collect::<Vec<ThreadId>>();
        let stops = now.stops.0;
        now.wanted.extend(&named);
        self.bell.notify_all();
        while named.iter().any(|id| now.lacks(*id)) {
            if now.is_over || now.stops.0 != stops {
                return Err(Error::Unavailable(now.stops.1.clone()));
            }
            self.bell.wait(&mut now);
        }
        Ok(())
    }

    /// The next one to bring in, and whether somebody asked for it: of `all`, or only of those that somebody or
    /// something waits for.
    pub(super) fn next(&self, all: bool) -> Option<(ThreadId, bool)> {
        self.wanted().map(|id| (id, true)).or_else(|| {
            let Now { left, order, awaited, .. } = &mut *self.now.lock();
            order.retain(|id| left.contains(id));
            let next = order.iter().rposition(|id| all || awaited.contains(id))?;
            Some((order.remove(next), false))
        })
    }

    /// Has this one come before the others.
    fn want(&self, id: ThreadId) {
        self.now.lock().wanted.push(id);
        self.bell.notify_all();
    }

    /// This one is in the trash, and all of it that comes by itself is here.
    pub(super) fn sleeps(&self, id: ThreadId) {
        let mut now = self.now.lock();
        now.left.remove(&id);
        now.asleep.insert(id);
        now.under_way.retain(|one| *one != id);
        self.bell.notify_all();
    }

    /// This one is not in the trash any more, and comes like the others.
    pub(super) fn wake(&self, id: ThreadId) {
        let mut now = self.now.lock();
        if now.asleep.remove(&id) {
            now.left.insert(id);
            now.order.push(id);
        }
        self.bell.notify_all();
    }

    /// Nobody can ask for this one any more.
    pub fn forget(&self, id: ThreadId) {
        let mut now = self.now.lock();
        now.asleep.remove(&id);
        now.left.remove(&id);
        self.bell.notify_all();
    }

    /// Waits until one is to be brought in. Says no when there is none that anybody could ask for.
    pub(super) fn is_asked(&self) -> bool {
        let mut now = self.now.lock();
        while now.left.is_empty() && now.wanted.is_empty() && !now.asleep.is_empty() {
            self.bell.wait(&mut now);
        }
        !now.left.is_empty() || !now.asleep.is_empty()
    }

    /// One that somebody waits for.
    pub(super) fn wanted(&self) -> Option<ThreadId> {
        let now = &mut *self.now.lock();
        while let Some(id) = now.wanted.pop() {
            if now.lacks(id) && !now.under_way.contains(&id) {
                return Some(id);
            }
        }
        None
    }

    /// Whether it is to be brought in now: it is not here, and nobody is at it.
    pub(super) fn begin(&self, id: ThreadId) -> bool {
        let mut now = self.now.lock();
        let begins = now.lacks(id) && !now.under_way.contains(&id);
        if begins {
            now.under_way.push(id);
        }
        begins
    }

    pub(super) fn arrived(&self, id: ThreadId) {
        let mut now = self.now.lock();
        now.left.remove(&id);
        now.asleep.remove(&id);
        now.under_way.retain(|one| *one != id);
        self.bell.notify_all();
    }

    /// Nothing comes in now, for a reason that whoever waits is told. It may be the fault of `one` alone: the others go
    /// first the next time.
    pub(super) fn stop(&self, one: Option<ThreadId>, why: String) {
        let mut now = self.now.lock();
        now.under_way.clear();
        now.wanted.clear();
        now.order.splice(0..0, one);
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
    Ok(tx.app.coming.is_left(id) && came(tx, id)?.is_some_and(|came| came <= ASLEEP))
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
        let [first, last] = [1, 2].map(id);
        let coming = Coming::default();
        coming.expect(vec![first, last], [last].into(), [].into());
        let bringing = coming.begins();
        let next = [coming.next(false), coming.next(false)];
        assert_eq!(next, [Some((last, false)), None], "only what something waits for");
        coming.arrived(last);
        coming.wait(&format!(r#"{{"threadId":"{last}"}}"#)).unwrap();
        drop(bringing);
        let refused = coming.wait(&format!(r#"{{"threadId":"{first}"}}"#)).unwrap_err();
        assert!(refused.problem().message.contains("Start Boite again"));
    }

    #[test]
    fn what_is_in_the_trash_comes_only_when_somebody_asks() {
        let [lives, deleted, helper] = [1, 2, 3].map(id);
        let coming = Coming::default();
        coming.expect(vec![lives, deleted], [].into(), [helper].into());
        assert_eq!(coming.next(true), Some((lives, false)));
        coming.arrived(lives);
        assert_eq!(coming.next(true), Some((deleted, false)));
        coming.sleeps(deleted);
        assert!(coming.is_empty() && coming.is_left(deleted) && coming.next(true).is_none(), "nothing waits for them");
        std::thread::scope(|scope| {
            let asks = scope.spawn(|| coming.wait(&format!(r#"["{deleted}"]"#)));
            assert!(coming.is_asked());
            assert_eq!(coming.next(true), Some((deleted, true)));
            coming.arrived(deleted);
            asks.join().unwrap().unwrap();
        });
        coming.wake(helper);
        assert!(coming.is_asked() && !coming.is_empty(), "it lives");
        coming.forget(helper);
        assert!(!coming.is_asked(), "there is nobody left to ask for");
    }

    fn id(number: u8) -> ThreadId {
        format!("thr_{number:020}").parse().unwrap()
    }
}
