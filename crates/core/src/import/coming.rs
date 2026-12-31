//! The conversations that are on the list and whose words are still to come. Whoever asks for one has it brought in
//! before the others, and waits until it is here: it is never seen without what was said in it, and nothing begins in it.
//! Those [in the trash](super::trash) come behind all others, or when somebody asks.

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
    collections::{HashMap, HashSet},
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
    /// Nobody sees these: they come once all others are here, or when somebody asks for them.
    asleep: HashSet<ThreadId>,
    /// The words of these are here, and the rest comes once they are on the list again.
    apart: HashSet<ThreadId>,
    /// A person or an agent waits for these. The last is the first to come.
    wanted: Vec<ThreadId>,
    /// Only a list waits for these: they come once nobody waits for another.
    listed: Vec<ThreadId>,
    /// Those whose words are being written. One can have another come first.
    under_way: Vec<ThreadId>,
    /// These could not come in, and since when. They are tried again a rest later, or when somebody asks.
    failed: HashMap<ThreadId, Instant>,
    /// One more is on the list since the last rest.
    has_more: bool,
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

    /// How many come behind all others.
    pub(super) fn asleep(&self) -> usize {
        self.now.lock().asleep.len()
    }

    /// Whether a conversation is without its words.
    pub fn is_left(&self, id: ThreadId) -> bool {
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
            let Now { left, order, awaited, failed, .. } = &mut *self.now.lock();
            order.retain(|id| left.contains(id));
            let next = order.iter().rposition(|id| (all || awaited.contains(id)) && !failed.contains_key(id))?;
            Some((order.remove(next), false))
        })
    }

    /// Has this one come before the others.
    fn want(&self, id: ThreadId) {
        self.now.lock().wanted.push(id);
        self.bell.notify_all();
    }

    /// One in the trash that nobody asked for.
    pub(super) fn sleeper(&self) -> Option<ThreadId> {
        let now = self.now.lock();
        now.asleep.iter().find(|id| !now.under_way.contains(id) && !now.failed.contains_key(id)).copied()
    }

    /// The conversations on the list that are still to come.
    pub(super) fn left(&self) -> Vec<ThreadId> {
        self.now.lock().left.iter().copied().collect()
    }

    /// How many could not come in, and are not to be tried again yet.
    pub(super) fn failed(&self) -> usize {
        self.now.lock().failed.len()
    }

    /// This one cannot come in now, and whoever waits for it is told why. The others go on, and go first.
    pub(super) fn fails(&self, id: ThreadId, why: &str) {
        let mut now = self.now.lock();
        let Now { under_way, order, wanted, listed, held, failed, .. } = &mut *now;
        [under_way, order, wanted, listed].into_iter().for_each(|ids| ids.retain(|one| *one != id));
        order.insert(0, id);
        failed.insert(id, Instant::now());
        let (told, others) = mem::take(held).into_iter().partition::<Vec<_>, _>(|(ids, _)| ids.contains(&id));
        *held = others;
        drop(now);
        self.bell.notify_all();
        told.into_iter().for_each(|(_, go)| go(Err(Error::Unavailable(why.into()))));
    }

    /// This one is in the trash, and all of it that somebody may look for soon is here.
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
            now.failed.remove(&id);
            now.has_more = true;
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

    /// Waits until one is to be brought in: one that somebody asks for, or of `all` those asleep. Says no when there is
    /// none that anybody could ask for.
    pub(super) fn is_asked(&self, all: bool) -> bool {
        let mut now = self.now.lock();
        while now.left.is_empty() && !now.is_asked() && !now.is_done() && !(all && !now.asleep.is_empty()) {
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

    /// Nothing comes in now, for a reason that whoever waits is told.
    pub(super) fn stop(&self, why: String) {
        let mut now = self.now.lock();
        now.under_way.clear();
        now.wanted.clear();
        now.listed.clear();
        now.why = why;
        self.ring(now, true);
    }

    /// Waits until somebody asks for one, until one more is on the list, or for `pause`. Those that failed that long ago
    /// are tried again, however often it was cut short.
    pub(super) fn rest(&self, pause: Duration) {
        let mut now = self.now.lock();
        let until = now.failed.values().min().copied().unwrap_or_else(Instant::now) + pause;
        while !now.is_asked() && !now.has_more && !self.bell.wait_until(&mut now, until).timed_out() {}
        if until <= Instant::now() {
            now.failed.clear();
        }
        now.has_more = false;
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
    fn what_is_in_the_trash_comes_last_or_when_somebody_asks() {
        let [lives, deleted, helper] = [1, 2, 3].map(id);
        let coming = Coming::default();
        coming.expect(vec![lives, deleted], [].into(), [[helper].into(), [].into()]);
        assert_eq!(coming.next(true), Some((lives, false)));
        coming.arrived(lives, false);
        assert_eq!(coming.next(true), Some((deleted, false)));
        coming.sleeps(deleted);
        assert!(coming.is_empty() && coming.is_left(deleted) && coming.next(true).is_none(), "nothing waits for them");
        assert!(coming.is_asked(true) && coming.begin(helper), "they come all the same");
        assert_eq!(coming.sleeper(), Some(deleted), "somebody is at the other");
        coming.sleeps(helper);
        std::thread::scope(|scope| {
            let asks = scope.spawn(|| coming.wait(&format!(r#"["{deleted}"]"#)));
            assert!(coming.is_asked(false));
            assert_eq!(coming.next(true), Some((deleted, true)));
            coming.arrived(deleted, true);
            asks.join().unwrap().unwrap();
        });
        coming.wake(helper);
        assert!(coming.is_asked(false) && !coming.is_empty(), "it lives");
        let began = Instant::now();
        coming.rest(Duration::from_secs(60));
        assert!(began.elapsed() < Duration::from_secs(30), "one that lives again does not wait for the rest to end");
        assert!(!coming.now.lock().has_more, "and cuts one rest short, not all");
        coming.forget(helper);
        assert!(!coming.is_left(deleted) && !coming.is_done(), "there is more to come with its row");
        coming.wake(deleted);
        assert_eq!((coming.is_asked(false), coming.next(true)), (true, Some((deleted, false))));
        coming.arrived(deleted, false);
        assert!(!coming.is_asked(true), "there is nobody left to ask for");
    }

    #[test]
    fn one_that_cannot_come_stops_no_other() {
        let [fails, other, asleep] = [1, 2, 3].map(id);
        let coming = Coming::default();
        coming.expect(vec![fails, other], [].into(), [[asleep].into(), [].into()]);
        let (tell, told) = mpsc::channel();
        for one in [fails, other] {
            let tell = tell.clone();
            coming.once_here(vec![one], false, move |here| tell.send((one, here.is_ok())).unwrap());
        }
        assert_eq!([(); 2].map(|()| coming.wanted()), [Some(other), Some(fails)]);
        assert!(coming.begin(other) && coming.begin(fails));
        coming.fails(fails, "a reason");
        assert_eq!(told.try_recv(), Ok((fails, false)), "whoever waits for it is told");
        assert!(told.try_recv().is_err() && !coming.begin(other), "the other is still on its way");
        coming.arrived(other, false);
        assert_eq!(told.try_recv(), Ok((other, true)));
        assert_eq!((coming.next(true), coming.sleeper()), (None, Some(asleep)), "it is not tried over and over");
        coming.once_here(vec![fails], false, |_| {});
        assert_eq!(coming.next(true), Some((fails, true)), "but for whoever asks again");
        coming.fails(fails, "a reason");
        coming.fails(asleep, "a reason");
        assert_eq!((coming.failed(), coming.sleeper()), (2, None));
        coming.rest(Duration::ZERO);
        assert_eq!((coming.next(true), coming.sleeper()), (Some((fails, false)), Some(asleep)), "or after a rest");
        assert!(coming.begin(fails), "nobody is at it any more");
        coming.fails(fails, "a reason");
        let (began, pause) = (Instant::now(), Duration::from_millis(50));
        while coming.failed() > 0 {
            coming.once_here(vec![asleep], false, |_| {});
            coming.rest(pause);
            assert_eq!(coming.next(true), Some((asleep, true)));
            assert!(began.elapsed() < Duration::from_secs(20), "it waits for as long as somebody asks for others");
        }
        assert!(began.elapsed() >= pause, "it is tried again too soon");
    }

    fn id(number: u8) -> ThreadId {
        format!("thr_{number:020}").parse().unwrap()
    }
}
