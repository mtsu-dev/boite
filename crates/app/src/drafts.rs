//! What is written and not sent, in the box of each conversation. The core keeps it, so that a person goes on with it on
//! another device, and it sends what waits for a conversation to be free, whether a window is open or not.

mod aside;
mod both;
mod came;
mod early;
mod going;
mod held;
mod instead;
mod known;
mod queue;
pub mod ready;
mod room;
mod rows;
mod undone;
mod unsaved;
mod written;

pub use aside::DRAFTS;
pub use came::bring;
pub use held::Held;
pub use instead::Instead;
pub use known::{KNOWN, Known, read as read_known};
pub use room::Next;
pub use rows::{Entry, STARTS_LATER, Wish, loose, of, row, tall};
pub use written::{Written, failure};

use crate::{app::Shown, commands, files::File, kept::Carried, link, store::Conversation};
use api::{
    MessageId, Problem, ProjectId, ThreadId, Time, code,
    composer::{Key, PutAnswer, PutParams, Queued, Record, Section},
};
use aside::Aside;
use ready::Ready;
use std::{
    collections::{HashMap, HashSet},
    hash::{Hash, Hasher},
    path::Path,
};
use written::Sent;

/// How long the core knows of a draft that was sent or deleted, in milliseconds, but for a day: its clock is another one.
const STAYS: i64 = 29 * 24 * 60 * 60 * 1000;

/// A conversation that is not sent yet, besides the first one of each project. It is the same one wherever it begins,
/// which another device may change.
#[derive(Clone, Copy, Debug)]
pub struct Unsent {
    /// What the core knows it by.
    id: &'static str,
    /// None has a folder of its own, made when it begins.
    pub project: Option<ProjectId>,
    /// Nothing of it is kept.
    pub incognito: bool,
}

impl PartialEq for Unsent {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for Unsent {}

impl Hash for Unsent {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl Unsent {
    /// The first of those that have no project.
    pub const ANYWHERE: Self = Self { id: "window-drafts", project: None, incognito: false };

    /// A person writes few of them, and each is known as long as the window is open.
    fn new(id: String, project: Option<ProjectId>) -> Self {
        Self { id: id.leak(), project, incognito: false }
    }

    /// The one the core has by this name.
    fn known(id: String, project: Option<ProjectId>) -> Self {
        if id == Self::ANYWHERE.id && project.is_none() { Self::ANYWHERE } else { Self::new(id, project) }
    }

    /// What the next window knows it by.
    pub const fn name(self) -> &'static str {
        self.id
    }

    pub fn private() -> Self {
        Self { incognito: true, ..Self::new(MessageId::new().to_string(), None) }
    }
}

impl Shown {
    /// The draft that had this name in the window before, or the first of its project.
    pub fn again(project: Option<ProjectId>, name: Option<String>) -> Self {
        let other = name.filter(|name| name != Unsent::ANYWHERE.id);
        other.map_or_else(|| Self::draft_of(project), |name| Self::Unsent(Unsent::new(name, project)))
    }
}

#[derive(Default)]
pub struct Drafts {
    boxes: HashMap<Shown, Written>,
    /// What the person put aside, to write something else first.
    pub aside: Aside,
    /// What the app that came before this window left.
    pub carried: Carried,
    /// What of it is kept here, for when the core is away.
    kept_here: held::Mark,
    /// What the core has of it, kept here too.
    known_here: known::Mark,
    /// The conversations that the core made of drafts that waited for it.
    begun: Vec<(Shown, ThreadId)>,
    /// The conversation that is made ready for what is being written.
    pub ready: Ready,
    /// How many times something went to the core.
    letters: u64,
    /// How many times the core was there again.
    links: u64,
}

/// A box on its way to the core: whose it is, and which one.
pub type Letter = (Shown, u64);

/// Whether the core may have let go of it by now.
fn is_old(record: &Record) -> bool {
    Time::now().0 - record.updated_at.0 >= STAYS
}

/// Where the core keeps the box of what is shown.
fn key(shown: Shown) -> Option<Key> {
    match shown {
        Shown::Nothing | Shown::Activity | Shown::Incidents | Shown::People | Shown::Settings(_) => None,
        Shown::Thread(thread) => Some(Key { section: Section::Inputs, id: thread.to_string() }),
        Shown::Draft(project) => Some(Key { section: Section::Drafts, id: format!("window-{project}") }),
        Shown::Unsent(draft) => (!draft.incognito).then(|| Key { section: Section::Drafts, id: draft.id.into() }),
    }
}

impl Drafts {
    /// With what was set aside in the window that had this folder before.
    pub fn new(folder: &Path) -> Self {
        Self { aside: Aside::read(folder), carried: Carried::read(folder), ..Self::default() }
    }

    pub fn of(&mut self, shown: Shown) -> &mut Written {
        self.boxes.entry(shown).or_default()
    }

    pub fn get(&self, shown: Shown) -> Option<&Written> {
        self.boxes.get(&shown)
    }

    /// What was just sent from what is in view and does not show in it yet: a person sees it leave at once.
    pub fn going(&self, shown: Shown, open: Option<&Conversation>) -> Vec<Queued> {
        let Some(written) = self.get(shown) else { return Vec::new() };
        let all: Vec<_> = match shown {
            Shown::Thread(thread) => written.going(open.filter(|open| open.thread == thread)).collect(),
            _ => written.starting().collect(),
        };
        all.into_iter().filter(|item| commands::is_said(&item.text)).cloned().collect()
    }

    /// The conversations where something is written and not sent.
    pub fn unsent(&self) -> HashSet<ThreadId> {
        let written = self.boxes.iter().filter(|(_, written)| !written.is_empty());
        written.filter_map(|(shown, _)| if let Shown::Thread(id) = shown { Some(*id) } else { None }).collect()
    }

    /// Whose box this record is. One of a draft nobody knows here, and that is empty, is of none.
    fn place(&mut self, record: &Record) -> Option<Shown> {
        let id = &record.key.id;
        if record.key.section == Section::Inputs {
            return id.parse().ok().map(Shown::Thread);
        }
        let mut known =
            self.boxes.keys().copied().find(|shown| matches!(shown, Shown::Unsent(draft) if draft.id == id));
        let draft = record.value.as_ref().and_then(|value| value.draft.as_ref());
        if known.is_none()
            && let Some(project) = id.strip_prefix("window-").and_then(|id| id.parse().ok())
        {
            let first = Shown::Draft(project);
            if draft.is_none_or(|draft| draft.project_id == Some(project)) {
                return Some(first);
            }
            // It is one of the others from now on, by the name it had.
            let now = Shown::Unsent(Unsent::new(id.clone(), Some(project)));
            let written = self.boxes.remove(&first).unwrap_or_default();
            self.boxes.insert(now, written);
            known = Some(now);
        }
        let Some(draft) = draft else { return known };
        if let Some(Shown::Unsent(before)) = known {
            // Another device had it begin elsewhere.
            let now = Shown::Unsent(Unsent { project: draft.project_id, ..before });
            if let Some(written) = self.boxes.remove(&Shown::Unsent(before)) {
                self.boxes.insert(now, written);
            }
            return Some(now);
        }
        Some(Shown::Unsent(Unsent::known(id.clone(), draft.project_id)))
    }

    /// What the first one of a project became, once another device had it begin elsewhere.
    fn moved(&self, first: Shown) -> Option<Shown> {
        let Shown::Draft(project) = first else { return None };
        let id = format!("window-{project}");
        self.boxes.keys().copied().find(|shown| matches!(shown, Shown::Unsent(draft) if draft.id == id))
    }

    /// The same one, in the project it begins in by now.
    pub fn named(&self, shown: Shown) -> Shown {
        let shown = self.moved(shown).unwrap_or(shown);
        let known = self.boxes.get_key_value(&shown).filter(|(_, written)| !written.is_vacant());
        known.map_or(shown, |(known, _)| *known)
    }

    pub fn is_vacant(&self, shown: Shown) -> bool {
        self.get(shown).is_none_or(Written::is_vacant)
    }

    /// A draft of this project where nothing is written: its first one, or another.
    pub fn vacant(&self, project: Option<ProjectId>) -> Shown {
        let first = Shown::draft_of(project);
        if self.is_vacant(first) && self.moved(first).is_none() {
            return first;
        }
        let same = |shown: &Shown| matches!(shown, Shown::Unsent(it) if it.project == project && !it.incognito);
        let empty = self.boxes.keys().copied().find(|shown| same(shown) && self.is_vacant(*shown));
        empty.unwrap_or_else(|| Shown::Unsent(Unsent::new(MessageId::new().to_string(), project)))
    }

    /// Takes what is written in one to another.
    pub fn carry(&mut self, from: Shown, to: Shown) {
        if from == to {
            return;
        }
        let Some(left) = self.boxes.get_mut(&from) else {
            return;
        };
        let (text, files, choice) = (left.text.clone(), std::mem::take(&mut left.files), left.choice.take());
        left.points.follow(&text);
        let (points, was_private) = (left.points.all().to_vec(), left.private);
        left.clear();
        let written = self.of(to);
        // The core forgets what a private box had with that box: it is given its pictures again.
        let is_freed = was_private && !written.private;
        let files = files.into_iter().map(|file| if is_freed { file.again().unwrap_or(file) } else { file }).collect();
        // One that waited and was erased here waits again, before anything else is here.
        written.part();
        written.choice = choice.or(written.choice.take());
        written.bring(files);
        written.restores(&text, points);
        written.typed(0.0);
        self.aside.carry(from, to);
    }

    /// The same from a draft to the conversation it became, which runs on what was chosen for it.
    pub fn goes_on(&mut self, from: Shown, to: Shown) {
        let Some(left) = self.boxes.get_mut(&from).filter(|left| !left.is_empty()) else {
            return self.aside.carry(from, to);
        };
        left.choice = None;
        self.carry(from, to);
    }

    pub fn forget(&mut self, shown: Shown) {
        key(shown).into_iter().for_each(|key| self.drops_held(&key));
        self.boxes.remove(&shown);
        self.aside.forget(shown);
    }

    /// Sets the text of a box aside, and puts there what was before. Says whether that left the box empty, unless there
    /// was nothing to do, and why the next window will not have it.
    pub fn set_aside(&mut self, shown: Shown) -> (Option<bool>, Option<String>) {
        let written = self.boxes.entry(shown).or_default();
        let place = Aside::place(shown, written.private);
        if written.text.trim().is_empty() && !self.aside.has(&place) {
            return (None, None);
        }
        let (back, problem) = self.aside.swap(place, written.put_aside());
        written.text = back.unwrap_or_default();
        (Some(written.text.is_empty()), problem)
    }

    /// Whose box the file of this number is in by now.
    pub fn home(&self, number: u64) -> Option<Shown> {
        let holds = |(_, written): &(&Shown, &Written)| written.has_file(number);
        self.boxes.iter().find(holds).map(|(shown, _)| *shown)
    }

    /// Where the file of this number is by now.
    pub fn holding(&mut self, number: u64) -> Option<&mut Written> {
        self.boxes.values_mut().find(|written| written.has_file(number))
    }

    /// The boxes where something was read that the core does not have, be it more than it takes at once with `all`.
    pub fn waiting(&self, all: bool) -> Vec<Shown> {
        let waits =
            |written: &Written| if all { written.files.iter().any(File::is_ready) } else { written.is_waiting() };
        self.boxes.iter().filter(|(_, written)| waits(written)).map(|(shown, _)| *shown).collect()
    }

    /// Which connection to the core this is.
    pub const fn link(&self) -> u64 {
        self.links
    }

    /// Whether the core has yet to learn that a box holds this file, which it does not give before. It is told at once.
    pub fn is_writing(&mut self, asset: &str) -> bool {
        let holds = |written: &&mut Written| written.asked && written.files.iter().any(|file| file.is(asset));
        let Some(written) = self.boxes.values_mut().find(holds) else {
            return false;
        };
        written.due = written.due.and(Some(0.0));
        written.due.is_some() || written.sent.is_some()
    }

    /// The record to ask for, the first time a box is seen.
    pub fn missing(&mut self, shown: Shown) -> Option<Key> {
        let key = key(shown)?;
        (!std::mem::replace(&mut self.of(shown).asked, true)).then_some(key)
    }

    /// The core is new, or was away: what it has may be older or newer than this.
    pub fn again(&mut self) {
        self.ready = Ready::default();
        self.links += 1;
        self.known_here.is_whole = false;
        self.known_here.heard.clear();
        for written in self.boxes.values_mut() {
            written.answers = false;
            if written.is_private() {
                // The core had it for that connection alone.
                written.private = true;
                written.begins_anew();
                // It said nothing of it yet: what it refuses is told, and stays.
                written.returns = false;
            }
            // What was asked as it started is still to be answered, or never will be.
            written.insists();
            written.unheard.extend(written.sent.take());
            // What it does not have goes to it wherever the person is by now.
            written.asked = written.is_unsure();
            written.due = (written.asked || written.is_lost).then_some(0.0);
        }
    }

    /// Another machine takes the place of the one that all of this was written for, and hears of nothing of it. The disk
    /// has it by now, for that one. What was set aside for the new one is in this folder.
    #[cfg(any(target_os = "android", test))]
    pub fn begins_elsewhere(&mut self, folder: &Path) {
        *self = Self { letters: self.letters, links: self.links, ..Self::new(folder) };
    }

    /// The window goes: what the core does not have is due, also what was written in the frame that broke. The disk is to
    /// have it first, since the core may take longer than the window has.
    pub fn leave(&mut self) {
        for written in self.boxes.values_mut().filter(|written| !written.answers) {
            if written.is_unsure() || written.sent.is_some() {
                (written.due, written.is_lost) = (Some(0.0), true);
            }
        }
    }

    /// What is to be written down now, and in how many seconds something else will be. The disk has what the core takes
    /// too long to answer for.
    pub fn due(&mut self, now: f64) -> (Vec<(Letter, PutParams)>, Option<f64>) {
        let mut puts = Vec::new();
        if let Some(left) = self.waits_until(now) {
            return (puts, Some(left));
        }
        for (shown, written) in self.boxes.iter_mut().filter(|(_, written)| written.can_leave()) {
            if written.due.is_some_and(|due| due <= now) && written.sent.is_none() {
                written.due = None;
                let Some(key) = key(*shown).filter(|_| written.is_unsure()) else {
                    // It may have been written, then erased.
                    written.is_lost = false;
                    continue;
                };
                // The answer says what the core has, for a box that nobody looked at yet.
                (written.asked, written.newer) = (true, None);
                self.letters += 1;
                let expected_revision = written.base.as_ref().map_or(0, |record| record.revision);
                let value = written.value(*shown);
                let input = value.as_ref().map(|value| value.input.clone()).unwrap_or_default();
                let (number, link, now) = (self.letters, self.links, written.now.take());
                let (send_now, send_now_for) = (now.is_some(), now.clone());
                let unheard = written.unheard_of();
                written.sent = Some(Sent { number, link, revision: expected_revision, input, now });
                puts.push((
                    (*shown, self.letters),
                    PutParams { key, value, expected_revision, send_now, send_now_for, unheard },
                ));
            }
            if key(*shown).is_some() {
                written.is_alone(now, true);
            }
        }
        if !puts.is_empty() {
            self.kept_here.goes(now);
        }
        let next = self
            .boxes
            .values()
            .filter(|written| written.can_leave())
            .flat_map(|written| [written.due.filter(|_| written.sent.is_none()), written.for_disk()]);
        (puts, next.flatten().min_by(f64::total_cmp).map(|due| due - now))
    }

    /// The same while the core is away: nothing leaves, so that the person can still change it, and the disk has it soon.
    /// All of it is due once the core is [back](Self::again).
    pub fn stays(&mut self, now: f64) -> Option<f64> {
        for written in self.boxes.values_mut().filter(|written| written.can_leave()) {
            if written.is_alone(now, false) {
                // It stays there as it is until the person writes again.
                written.rests();
            }
        }
        let next = self.boxes.values().filter(|written| written.can_leave()).filter_map(Written::for_disk);
        next.min_by(f64::total_cmp).map(|due| due - now)
    }

    /// A core that is there was too busy for some of it: that is due again.
    pub fn retry(&mut self) {
        let waits = |written: &&mut Written| written.can_leave() && written.sent.is_none() && written.is_unsure();
        self.boxes.values_mut().filter(waits).for_each(|written| written.due = Some(0.0));
    }

    /// Whether the core still has to say that it has something.
    pub fn waits(&self) -> bool {
        self.boxes.values().any(|written| written.sent.is_some())
    }

    /// Whether a file of a box that is to be written down is on its way to the core. One that waits for it is kept here.
    pub fn is_coming(&self) -> bool {
        self.boxes.values().any(|written| written.asked && !written.answers && written.is_on_its_way())
    }

    /// Whether a file is still being read here, for a box that is to be written down.
    pub fn is_reading(&self) -> bool {
        self.boxes.values().any(|written| !written.answers && written.is_reading())
    }

    /// Whether something is on its way to the core, or soon will be.
    pub fn is_kept_soon(&self) -> bool {
        let is_soon = |written: &Written| {
            written.sent.is_some() || written.due.is_some() || written.is_lost && written.refused.is_none()
        };
        self.boxes.values().any(|written| written.asked && is_soon(written))
    }

    /// The conversation of this box was erased for good. What the core never heard of stays.
    pub fn erased(&mut self, shown: Shown) {
        key(shown).into_iter().for_each(|key| self.drops_held(&key));
        if self.boxes.get(&shown).is_some_and(Written::is_all_heard) {
            self.forget(shown);
        }
    }

    /// A record as the core has it now.
    pub fn hear(&mut self, record: Record) {
        let Some(record) = self.waits_for_disk(record) else { return };
        if let Some((from, thread)) = self.begins(&record) {
            self.begun.push((from, thread));
            self.passes_on(from, Shown::Thread(thread), &record);
        }
        if let Some(shown) = self.place(&record) {
            let link = self.links;
            let written = self.of(shown);
            let is_first = std::mem::replace(&mut written.told, link) != link;
            written.recalled = false;
            let is_over = written.base.as_ref().filter(|base| base.revision > 0).and_then(|base| {
                // It let go of that box, or lost what came last, and there may be another one since. What it says late of
                // a box is older too, but not the first it says of it.
                let is_later = record.revision <= base.revision && record.updated_at > base.updated_at;
                let is_lost = record.revision < base.revision && (is_first || record.revision == 0);
                // That of a conversation is let go of with it, which the core says as it is given the box again.
                (is_later || is_lost).then_some(is_old(base) && record.key.section == Section::Drafts)
            });
            if let Some(is_over) = is_over {
                if is_over && written.is_all_heard() {
                    // It was sent or deleted long ago, and nobody wrote there since.
                    *written = Written { asked: true, told: link, ..Written::default() };
                } else {
                    written.begins_anew();
                }
            }
            written.take(record);
            // What came may leave a difference that nobody writes.
            if written.changed() {
                written.due.get_or_insert(0.0);
            }
        }
    }

    /// The draft that this conversation was: its first prompt goes from the box of one to that of the other.
    fn begins(&self, record: &Record) -> Option<(Shown, ThreadId)> {
        if record.key.section != Section::Inputs {
            return None;
        }
        let first = &record.value.as_ref()?.input.queued.first()?.id;
        let had = |written: &Written| written.queued.iter().chain(&written.leaving).any(|item| item.id == *first);
        let (from, _) = self.boxes.iter().find(|(shown, written)| shown.draft().is_some() && had(written))?;
        Some((*from, record.key.id.parse().ok()?))
    }

    /// What was sent in the draft since, or that nobody heard was there, goes after what the conversation has.
    fn passes_on(&mut self, from: Shown, to: Shown, record: &Record) {
        let Some(left) = self.boxes.get_mut(&from) else { return };
        let (mut leaving, owed) = (std::mem::take(&mut left.leaving), std::mem::take(&mut left.owed));
        let resent = std::mem::take(&mut left.resent);
        let gone = (std::mem::take(&mut left.withdrawn), std::mem::take(&mut left.dropped));
        let has = record.value.as_ref().map_or(&[][..], |value| &value.input.queued);
        leaving.retain(|item| has.iter().all(|known| known.id != item.id));
        if !leaving.is_empty() {
            let written = self.of(to);
            written.leaving.extend(leaving);
            written.owed.extend(owed);
            written.resent.extend(resent);
            written.due = Some(0.0);
        }
        // The core may have passed on some that were taken back or deleted in the draft just then.
        if has.iter().any(|known| gone.0.contains(&known.id) || gone.1.contains(&known.id)) {
            let written = self.of(to);
            written.withdrawn.extend(gone.0);
            written.dropped.extend(gone.1);
        }
    }

    /// A draft and the conversation that it was, once that is known. Each is told once.
    pub fn begun(&mut self, is_known: impl Fn(ThreadId) -> bool) -> Option<(Shown, ThreadId)> {
        let known = self.begun.iter().position(|(_, thread)| is_known(*thread))?;
        Some(self.begun.remove(known))
    }

    /// What became of a box that was written down. One that is not accepted means that another device was faster. Says why
    /// the core refuses to keep it, when that is news to the person.
    pub fn kept(&mut self, (shown, number): Letter, answer: Result<PutAnswer, Problem>) -> Option<String> {
        // Another device may have had it begin elsewhere meanwhile.
        let shown = self.moved(shown).unwrap_or(shown);
        if let Ok(answer) = &answer {
            self.drops_held(&answer.record.key);
        }
        let link = self.links;
        let written = self.of(shown);
        // Another one may have gone since, for this one was asked of a core that was not there yet.
        let is_last = written.sent.as_ref().is_some_and(|sent| sent.number == number);
        // A core that is there and too busy took none of it either.
        let is_unasked = matches!(
            &answer,
            Err(problem) if link::is_unasked(problem) || problem.code == code::UNAVAILABLE && !link::is_cut(problem)
        );
        let is_known = is_unasked || !matches!(&answer, Err(problem) if problem.code == code::UNAVAILABLE);
        let (is_told, mut news) = (answer.is_ok(), None);
        match answer {
            Ok(PutAnswer { accepted, record }) => {
                (written.told, written.recalled) = (link, false);
                if accepted {
                    written.has(number, &record);
                } else {
                    if is_last {
                        written.insists();
                    }
                    // The core forgot this box, and what waited in it.
                    let is_anew = written.base.take_if(|base| base.revision > record.revision).is_some();
                    // What was to wait there never did: the core has what it had.
                    let queued = written.input().map_or_else(Vec::new, |input| input.queued.clone());
                    let puts = written.sent.iter_mut().chain(&mut written.unheard);
                    puts.filter(|sent| is_anew || sent.number == number)
                        .for_each(|sent| sent.input.queued.clone_from(&queued));
                }
                (written.refused, written.is_gone, written.returns) = (None, false, false);
                written.take(record);
            }
            // All of it goes again once the core is back, also what was sent. The first one since it went may have reached
            // it, unless none was asked.
            Err(_) if is_unasked || !is_known => {
                written.is_lost = true;
                if is_last {
                    written.insists();
                }
                let last = written.sent.take_if(|sent| sent.number == number && !is_unasked);
                let is_first = |last: &Sent| {
                    written.unheard.iter().all(|sent| (sent.link, sent.revision) != (last.link, last.revision))
                };
                written.unheard.extend(last.filter(is_first));
            }
            // What it held is in the one that went since.
            Err(_) if !is_last => {}
            Err(Problem { message, data, .. }) => {
                written.is_gone = data.is_some_and(|data| data["reason"] == "thread-deleted");
                let is_alone = written.leaving.is_empty() && written.early.is_empty() && !written.is_reading();
                if written.is_gone && written.returns && is_alone && !written.has_bytes() && !written.has_flight() {
                    // The conversation was erased while this window was away.
                    *written = Written { asked: true, told: link, ..Written::default() };
                    return None;
                }
                written.is_lost = !written.is_gone;
                // In the order they were sent, before what was written since.
                let back = std::mem::take(&mut written.leaving);
                // One that went before this may have reached it.
                written.withdrawn.extend(back.iter().map(|item| item.id.clone()));
                let sent = !back.is_empty();
                back.into_iter().rev().for_each(|item| written.back(item));
                if sent || written.refused.as_ref() != Some(&message) {
                    written.refused = Some(message.clone());
                    news = Some(message);
                }
            }
        }
        written.sent.take_if(|sent| sent.number == number);
        written.unheard.retain(|sent| sent.number != number || !is_known);
        if is_told {
            // The core answers in the order it was asked: none before this one is on its way any more.
            written.unheard.retain(|sent| sent.number > number);
            written.due = written.is_unsure().then_some(0.0);
            written.is_lost &= written.due.is_some() || written.has_flight();
        }
        written.arrives();
        news
    }
}

#[cfg(test)]
mod tests;
