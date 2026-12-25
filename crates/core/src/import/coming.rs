//! The conversations that are on the list and whose words are still to come. Whoever asks for one has it brought in
//! before the others, and waits until it is here: it is never seen without what was said in it, and nothing begins in it.
//! Those [in the trash](super::trash) come only when somebody asks.

use super::{
    marks::{WORDS, came},
    notice::Notice,
};
use crate::{
    error::{Error, Result},
    store::Tx,
};
use api::{ThreadId, announcements::Announcement};
use parking_lot::{Condvar, Mutex, MutexGuard};
use std::{
    collections::HashSet,
    mem,
    sync::mpsc,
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
    /// The words of these are here, and the rest comes once they are on the list again.
    apart: HashSet<ThreadId>,
    /// A person or an agent waits for these. The last is the first to come.
    wanted: Vec<ThreadId>,
    /// Only a list waits for these: they come once nobody waits for another.
    listed: Vec<ThreadId>,
    /// Those whose words are being written. One can have another come first.
    under_way: Vec<ThreadId>,
    /// Why it last stopped.
    why: String,
    /// Nobody brings in what is left.
    is_over: bool,
    /// What a person is told of all this.
    notice: Option<Notice>,
    /// What is to be done once these are here, in the order in which it was asked for.
    held: Vec<(Vec<ThreadId>, Held)>,
}

type Held = Box<dyn FnOnce(Result<()>) + Send>;

/// Lasts as long as somebody brings them in. Whatever ends that, nobody waits for ever.
pub(super) struct Bringing<'a>(&'a Coming);

impl Drop for Bringing<'_> {
    fn drop(&mut self) {
        let mut now = self.0.now.lock();
        (now.is_over, now.notice) = (true, None);
        now.why = "What was said before in this conversation could not come in. Start Boite again to go on.".into();
        self.0.ring(now, true);
    }
}

impl Now {
    fn lacks(&self, id: ThreadId) -> bool {
        self.left.contains(&id) || self.asleep.contains(&id)
    }

    fn is_asked(&self) -> bool {
        !self.wanted.is_empty() || !self.listed.is_empty()
    }

    /// Whether nobody can ask for anything any more.
    fn is_done(&self) -> bool {
        self.left.is_empty() && self.asleep.is_empty() && self.apart.is_empty()
    }
}

impl Coming {
    /// Has these come, in this order. Something goes on in those of `awaited`. Those `asleep` wait to be asked for, and
    /// those `apart` to be on the list again.
    pub(super) fn expect(
        &self,
        ids: Vec<ThreadId>,
        awaited: HashSet<ThreadId>,
        [asleep, apart]: [HashSet<ThreadId>; 2],
    ) {
        let mut now = self.now.lock();
        now.left = ids.iter().copied().collect();
        (now.order, now.awaited, now.asleep, now.apart) = (ids, awaited, asleep, apart);
        now.order.reverse();
    }

    pub(super) fn begins(&self) -> Bringing<'_> {
        Bringing(self)
    }

    /// Whether all of them are here, but for the words of those in the trash.
    pub fn is_empty(&self) -> bool {
        self.now.lock().left.is_empty()
    }

    /// Whether there is nothing that anybody could ask for.
    pub(super) fn is_done(&self) -> bool {
        self.now.lock().is_done()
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

    /// The conversations still to come that a request names, wherever it does.
    pub fn named(&self, request: &str) -> Vec<ThreadId> {
        let now = self.now.lock();
        if now.left.is_empty() && now.asleep.is_empty() {
            return vec![];
        }
        let names = request.match_indices(THREAD).filter_map(|(at, _)| request.get(at..at + NAME)?.parse().ok());
        names.filter(|id| now.lacks(*id)).collect()
    }

    /// Has these come before the others, and does this when they are here, or cannot come now. What only a `list` shows
    /// of them holds up nobody who opens one.
    pub fn once_here(&self, ids: Vec<ThreadId>, is_list: bool, go: impl FnOnce(Result<()>) + Send + 'static) {
        let mut now = self.now.lock();
        let waits = if is_list { &mut now.listed } else { &mut now.wanted };
        waits.extend(&ids);
        now.held.push((ids, Box::new(go)));
        self.ring(now, false);
    }

    /// The same for whoever has nothing else to do.
    pub fn wait(&self, request: &str) -> Result<()> {
        let (tell, told) = mpsc::channel();
        self.once_here(self.named(request), false, move |here| drop(tell.send(here)));
        told.recv().unwrap_or_else(|_| Err(Error::Unavailable("Boite ended.".into())))
    }

    /// Has whoever waits look again, and does what was held for those that are here. When all `stops`, the others are told.
    fn ring(&self, mut now: MutexGuard<Now>, stops: bool) {
        let (mut due, mut held) = (vec![], vec![]);
        for (ids, go) in mem::take(&mut now.held) {
            match ids.iter().any(|id| now.lacks(*id)) {
                false => due.push((Ok(()), go)),
                true if stops || now.is_over => due.push((Err(Error::Unavailable(now.why.clone())), go)),
                true => held.push((ids, go)),
            }
        }
        now.held = held;
        drop(now);
        self.bell.notify_all();
        due.into_iter().for_each(|(here, go)| go(here));
    }

    /// The next one to bring in, and whether somebody asked for it: of `all`, or only of those that somebody or
    /// something waits for.
    pub(super) fn next(&self, all: bool) -> Option<(ThreadId, bool)> {
        self.wanted().or_else(|| self.asked(|now| &mut now.listed)).map(|id| (id, true)).or_else(|| {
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

    /// This one is on the list again, and comes like the others.
    pub(super) fn wake(&self, id: ThreadId) {
        let mut now = self.now.lock();
        if now.asleep.remove(&id) || now.apart.remove(&id) {
            now.left.insert(id);
            now.order.push(id);
        }
        self.bell.notify_all();
    }

    /// Nobody can ask for this one any more.
    pub fn forget(&self, id: ThreadId) {
        let mut now = self.now.lock();
        now.asleep.remove(&id);
        now.apart.remove(&id);
        now.left.remove(&id);
        self.ring(now, false);
    }

    /// Waits until one is to be brought in. Says no when there is none that anybody could ask for.
    pub(super) fn is_asked(&self) -> bool {
        let mut now = self.now.lock();
        while now.left.is_empty() && !now.is_asked() && !now.is_done() {
            self.bell.wait(&mut now);
        }
        !now.is_done()
    }

    /// One that somebody waits for.
    pub(super) fn wanted(&self) -> Option<ThreadId> {
        self.asked(|now| &mut now.wanted)
    }

    fn asked(&self, of: fn(&mut Now) -> &mut Vec<ThreadId>) -> Option<ThreadId> {
        let now = &mut *self.now.lock();
        while let Some(id) = of(now).pop() {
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

    /// This one is here, whole or `apart` from what comes with its row.
    pub(super) fn arrived(&self, id: ThreadId, is_apart: bool) {
        let mut now = self.now.lock();
        now.left.remove(&id);
        now.asleep.remove(&id);
        if is_apart {
            now.apart.insert(id);
        }
        now.under_way.retain(|one| *one != id);
        self.ring(now, false);
    }

    /// Nothing comes in now, for a reason that whoever waits is told. It may be the fault of `one` alone: the others go
    /// first the next time.
    pub(super) fn stop(&self, one: Option<ThreadId>, why: String) {
        let mut now = self.now.lock();
        now.under_way.clear();
        now.wanted.clear();
        now.listed.clear();
        now.order.splice(0..0, one);
        now.why = why;
        self.ring(now, true);
    }

    /// Waits until somebody asks for one, or for `pause`.
    pub(super) fn rest(&self, pause: Duration) {
        let mut now = self.now.lock();
        let until = Instant::now() + pause;
        while !now.is_asked() && !self.bell.wait_until(&mut now, until).timed_out() {}
    }
}

/// Whether a conversation still waits for what was said in it. Not any more in the change that has the last of it.
pub fn is_coming(tx: &Tx, id: ThreadId) -> Result<bool> {
    Ok(tx.app.coming.is_left(id) && came(tx, id)?.is_some_and(|came| came <= WORDS))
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
        coming.expect(vec![first, last], [last].into(), Default::default());
        let bringing = coming.begins();
        let next = [coming.next(false), coming.next(false)];
        assert_eq!(next, [Some((last, false)), None], "only what something waits for");
        coming.arrived(last, false);
        coming.wait(&format!(r#"{{"threadId":"{last}"}}"#)).unwrap();
        let (tell, told) = mpsc::channel();
        coming.once_here(vec![first], false, move |here| tell.send(here.is_err()).unwrap());
        assert_eq!((coming.wanted(), told.try_recv()), (Some(first), Err(mpsc::TryRecvError::Empty)));
        drop(bringing);
        assert!(told.try_recv().unwrap(), "whatever ends that, whoever waits is told");
        let refused = coming.wait(&format!(r#"{{"threadId":"{first}"}}"#)).unwrap_err();
        assert!(refused.problem().message.contains("Start Boite again"));
    }

    #[test]
    fn what_a_list_shows_holds_up_nobody_who_opens_one() {
        let [opened, listed, also, other] = [1, 2, 3, 4].map(id);
        let coming = Coming::default();
        coming.expect(vec![other, listed, also, opened], [].into(), Default::default());
        coming.once_here(vec![opened], false, |_| {});
        coming.once_here(vec![listed], true, |_| {});
        coming.once_here(vec![also], true, |_| {});
        assert_eq!(coming.next(true), Some((opened, true)));
        assert!(coming.begin(opened));
        assert_eq!(coming.wanted(), None, "the one that a person opened gives way to no list");
        coming.arrived(opened, false);
        assert_eq!([(); 2].map(|()| coming.next(false)), [Some((also, true)), Some((listed, true))]);
        coming.once_here(vec![listed], true, |_| {});
        coming.once_here(vec![other], false, |_| {});
        assert_eq!(coming.wanted(), Some(other), "and a list that is read gives way to a person");
    }

    #[test]
    fn what_is_in_the_trash_comes_only_when_somebody_asks() {
        let [lives, deleted, helper] = [1, 2, 3].map(id);
        let coming = Coming::default();
        coming.expect(vec![lives, deleted], [].into(), [[helper].into(), [].into()]);
        assert_eq!(coming.next(true), Some((lives, false)));
        coming.arrived(lives, false);
        assert_eq!(coming.next(true), Some((deleted, false)));
        coming.sleeps(deleted);
        assert!(coming.is_empty() && coming.is_left(deleted) && coming.next(true).is_none(), "nothing waits for them");
        std::thread::scope(|scope| {
            let asks = scope.spawn(|| coming.wait(&format!(r#"["{deleted}"]"#)));
            assert!(coming.is_asked());
            assert_eq!(coming.next(true), Some((deleted, true)));
            coming.arrived(deleted, true);
            asks.join().unwrap().unwrap();
        });
        coming.wake(helper);
        assert!(coming.is_asked() && !coming.is_empty(), "it lives");
        coming.forget(helper);
        assert!(!coming.is_left(deleted) && !coming.is_done(), "there is more to come with its row");
        coming.wake(deleted);
        assert_eq!((coming.is_asked(), coming.next(true)), (true, Some((deleted, false))));
        coming.arrived(deleted, false);
        assert!(!coming.is_asked(), "there is nobody left to ask for");
    }

    fn id(number: u8) -> ThreadId {
        format!("thr_{number:020}").parse().unwrap()
    }
}
