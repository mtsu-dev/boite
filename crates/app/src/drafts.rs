//! What is written and not sent, in the box of each conversation. The core keeps it, so that a person goes on with it on
//! another device, and it sends what waits for a conversation to be free, whether a window is open or not.

mod aside;
mod came;
mod early;
mod going;
mod held;
mod instead;
mod queue;
pub mod ready;
mod rows;
mod undone;
mod written;

pub use aside::DRAFTS;
pub use came::bring;
pub use held::Held;
pub use instead::Instead;
pub use rows::{Entry, STARTS_LATER, Wish, loose, of, row, tall};
pub use written::{Written, failure};

use crate::{app::Shown, commands, kept::Carried, link, store::Conversation};
use api::{
    MessageId, Problem, ProjectId, ThreadId, code,
    composer::{Key, PutAnswer, PutParams, Queued, Record, Section},
};
use aside::Aside;
use ready::Ready;
use std::{
    collections::{HashMap, HashSet},
    hash::{Hash, Hasher},
    path::Path,
};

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
    /// The conversations that the core made of drafts that waited for it.
    begun: Vec<(Shown, ThreadId)>,
    /// The conversation that is made ready for what is being written.
    pub ready: Ready,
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
        let first = id == Unsent::ANYWHERE.id && draft.project_id.is_none();
        let new = || Unsent::new(id.clone(), draft.project_id);
        Some(Shown::Unsent(if first { Unsent::ANYWHERE } else { new() }))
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
        let holds = |(_, written): &(&Shown, &Written)| written.has(number);
        self.boxes.iter().find(holds).map(|(shown, _)| *shown)
    }

    /// Where the file of this number is by now.
    pub fn holding(&mut self, number: u64) -> Option<&mut Written> {
        self.boxes.values_mut().find(|written| written.has(number))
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

    /// Those of the boxes that are not on screen, and hold what the core has yet to hear of.
    pub fn missing_beside(&mut self) -> Vec<Key> {
        let changed = |(shown, written): (&Shown, &Written)| (!written.asked && written.changed()).then_some(*shown);
        let changed: Vec<_> = self.boxes.iter().filter_map(changed).collect();
        changed.into_iter().filter_map(|shown| self.missing(shown)).collect()
    }

    /// The core is new, or was away: what it has may be older or newer than this.
    pub fn again(&mut self) {
        self.ready = Ready::default();
        for written in self.boxes.values_mut() {
            (written.asked, written.answers) = (false, false);
            written.due = written.changed().then_some(0.0);
        }
    }

    /// The window goes: what the core does not have is due, also what was written in the frame that broke.
    pub fn leave(&mut self) {
        self.boxes.values_mut().filter(|written| written.changed()).for_each(|written| written.due = Some(0.0));
    }

    /// What is to be written down now, and in how many seconds something else will be.
    pub fn due(&mut self, now: f64) -> (Vec<(Shown, PutParams)>, Option<f64>) {
        let mut puts = Vec::new();
        for (shown, written) in self.boxes.iter_mut().filter(|(_, written)| written.can_leave()) {
            if written.due.is_some_and(|due| due <= now) && written.sent.is_none() && written.asked {
                written.due = None;
                let Some(key) = key(*shown).filter(|_| written.changed()) else {
                    continue;
                };
                let expected_revision = written.base.as_ref().map_or(0, |record| record.revision);
                let value = written.value(*shown);
                written.sent = Some(value.as_ref().map(|value| value.input.clone()).unwrap_or_default());
                let (send_now, send_now_for) = (written.now.is_some(), written.now.take());
                puts.push((*shown, PutParams { key, value, expected_revision, send_now, send_now_for }));
            }
        }
        let next = self
            .boxes
            .values()
            .filter(|written| written.sent.is_none() && written.can_leave())
            .filter_map(|written| written.due);
        (puts, next.min_by(f64::total_cmp).map(|due| due - now))
    }

    /// The same while the core is away: nothing leaves, so that the person can still change it. All of it is due once the
    /// core is [back](Self::again).
    pub fn stays(&mut self, now: f64) -> Option<f64> {
        let (puts, next) = self.due(now);
        puts.into_iter().for_each(|(shown, _)| self.of(shown).sent = None);
        next
    }

    /// Whether the core still has to say that it has something.
    pub fn waits(&self) -> bool {
        self.boxes.values().any(|written| written.sent.is_some())
    }

    /// Whether a file of a box that is to be written down is on its way to the core. One that waits for it is kept here.
    pub fn is_coming(&self) -> bool {
        self.boxes.values().any(|written| written.asked && !written.answers && written.is_on_its_way())
    }

    /// Whether something is on its way to the core, or soon will be.
    pub fn is_kept_soon(&self) -> bool {
        self.boxes.values().any(|written| written.asked && (written.sent.is_some() || written.due.is_some()))
    }

    /// A record as the core has it now.
    pub fn hear(&mut self, record: Record) {
        if let Some((from, thread)) = self.begins(&record) {
            self.begun.push((from, thread));
            self.passes_on(from, Shown::Thread(thread), &record);
        }
        if let Some(shown) = self.place(&record) {
            self.of(shown).take(record);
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
        let has = record.value.as_ref().map_or(&[][..], |value| &value.input.queued);
        leaving.retain(|item| has.iter().all(|known| known.id != item.id));
        if !leaving.is_empty() {
            let written = self.of(to);
            written.leaving.extend(leaving);
            written.owed.extend(owed);
            written.due = Some(0.0);
        }
    }

    /// A draft and the conversation that it was, once that is known. Each is told once.
    pub fn begun(&mut self, is_known: impl Fn(ThreadId) -> bool) -> Option<(Shown, ThreadId)> {
        let known = self.begun.iter().position(|(_, thread)| is_known(*thread))?;
        Some(self.begun.remove(known))
    }

    /// What became of a box that was written down. One that is not accepted means that another device was faster. Says why
    /// the core refuses to keep it, when that is news to the person.
    pub fn kept(&mut self, shown: Shown, answer: Result<PutAnswer, Problem>) -> Option<String> {
        // Another device may have had it begin elsewhere since it left.
        let shown = self.moved(shown).unwrap_or(shown);
        let written = self.of(shown);
        let mut news = None;
        match answer {
            Ok(PutAnswer { accepted, record }) => {
                if accepted {
                    let sent = written.sent.as_ref().map_or(&[][..], |sent| &sent.queued);
                    written.leaving.retain(|item| sent.iter().all(|heard| heard.id != item.id));
                } else if let Some(sent) = &mut written.sent {
                    // What was to wait there never did: the core has what it had.
                    sent.queued = written
                        .base
                        .as_ref()
                        .and_then(|record| record.value.as_ref())
                        .map_or_else(Vec::new, |value| value.input.queued.clone());
                }
                written.refused = None;
                written.take(record);
                written.due = written.changed().then_some(0.0);
            }
            // All of it is asked again once the core is back, which drops what it had heard of.
            Err(problem) if problem.code == code::UNAVAILABLE => {
                if !link::is_unasked(&problem) {
                    written.lost.extend(written.sent.take());
                }
            }
            Err(Problem { message, .. }) => {
                // In the order they were sent, before what was written since.
                let back = std::mem::take(&mut written.leaving);
                let sent = !back.is_empty();
                back.into_iter().rev().for_each(|item| written.back(item));
                if sent || written.refused.as_ref() != Some(&message) {
                    written.refused = Some(message.clone());
                    news = Some(message);
                }
            }
        }
        written.sent = None;
        written.arrives();
        news
    }
}

#[cfg(test)]
mod tests;
