//! What is written in one box, and what waits there to be sent.

use super::{
    early::Early,
    instead::Instead,
    queue::{failed, ids},
};
use crate::{
    app::Shown,
    files::File,
    waiting::Wish,
    web::points::{self, Points},
};
use api::{
    MessageId, Time,
    composer::{Choice, Draft, Input, Named, Queued, Record, Value},
    references::PreviewReference,
};
use serde_json::Value as Any;

/// How long after the last letter it is written down, in seconds.
const PAUSE: f64 = 0.6;
/// Where a draft says when it was begun.
const CREATED: &str = "createdAt";

/// The box of one conversation.
#[derive(Default)]
pub struct Written {
    pub text: String,
    /// What the text names of pages of the web.
    pub points: Points,
    pub files: Vec<File>,
    pub instead: Option<Instead>,
    /// The files that came with a prompt to be replaced, by their numbers.
    pub brought: Vec<u64>,
    /// What a conversation that does not exist yet will run on, once the person chose.
    pub choice: Option<Choice>,
    /// Whether it begins in a worktree of its own, once that is known.
    pub worktree: Option<bool>,
    /// What waits for the conversation to be free, as the core has it.
    pub queued: Vec<Queued>,
    /// Sent, and here until it can leave.
    pub(super) early: Vec<Early>,
    /// Sent, and not in what the core has yet.
    pub(super) leaving: Vec<Queued>,
    /// How many of them are on their way to it.
    pub(super) gone: usize,
    /// The one that goes in the place of what runs.
    pub(super) now: Option<String>,
    /// The record this was last the same as.
    pub(super) base: Option<Record>,
    /// When to write it down.
    pub(super) due: Option<f64>,
    pub(super) asked: bool,
    /// When something was first written here, for a draft: the list has the newest first.
    pub(super) since: i64,
    /// Its files leave no trace either.
    pub private: bool,
    /// What is on its way to the core.
    pub(super) sent: Option<Input>,
    /// Why the core would not keep it the last time.
    pub(super) refused: Option<String>,
    /// An answer took what was here: the core gives its files only as long as they are written down.
    pub(super) answers: bool,
}

impl Written {
    pub fn typed(&mut self, now: f64) {
        self.due = Some(now + PAUSE);
        self.points.follow(&self.text);
        if self.since == 0 {
            self.since = Time::now().0;
        }
    }

    /// Nothing is written here, and nothing waits.
    pub fn is_vacant(&self) -> bool {
        self.is_empty() && self.is_free()
    }

    /// Takes back what was sent and did not begin.
    pub fn cancel(&mut self) {
        self.part();
        let waiting: Vec<_> = self.queued.drain(..).chain(self.leaving.drain(..)).collect();
        waiting.into_iter().rev().for_each(|item| self.back(item));
        self.due = Some(0.0);
    }

    pub fn delete(&mut self) {
        self.queued.clear();
        self.leaving.clear();
        self.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.files.is_empty() && self.points.pins().next().is_none()
    }

    /// Whether nothing waits here and nothing is replaced.
    pub fn is_free(&self) -> bool {
        self.queued.is_empty() && self.leaving.is_empty() && self.instead.is_none()
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.points.clear();
        self.files.clear();
        self.brought.clear();
        (self.instead, self.since) = (None, 0);
        self.due = Some(0.0);
    }

    /// Whether there is something to send, all of it with the core already. It waits for what goes in the place of a
    /// prompt.
    pub fn is_ready(&self) -> bool {
        !self.is_empty() && !self.is_going() && !self.is_coming()
    }

    /// Empties the box: what was in it, to be sent.
    pub fn leave(&mut self) -> Queued {
        let attachments = self.files.drain(..).filter_map(|file| file.named()).collect();
        (self.due, self.instead) = (Some(0.0), None);
        let text = std::mem::take(&mut self.text);
        let points = self.points.leave(&text);
        let mut item = item(text.trim().to_string(), attachments);
        if !points.is_empty() {
            item.more.insert(points::FIELD.into(), points::values(&points).into());
        }
        item
    }

    /// Whether the core has it written down that each file is here.
    pub fn is_kept(&self) -> bool {
        let kept = self.input().map_or(&[][..], |input| &input.attachments);
        self.names().iter().all(|name| kept.iter().any(|file| file.asset_id == *name))
    }

    /// Empties the box into an answer. Its files stay written down until [`Self::answered`].
    pub fn answer(&mut self) -> Queued {
        let given = self.leave();
        self.answers = !given.attachments.is_empty();
        given
    }

    pub fn answered(&mut self) {
        self.answers = false;
        self.due = Some(0.0);
    }

    /// Has the core send this once the conversation is free, or in the place of what runs.
    pub fn send(&mut self, item: Queued, now: bool) {
        if now {
            self.now = Some(item.id.clone());
        }
        self.leaving.push(item);
        self.due = Some(0.0);
    }

    pub fn take_out(&mut self, file: u64) {
        self.files.retain(|one| one.number != file);
        self.typed(0.0);
    }

    pub fn isolate(&mut self, on: bool) {
        self.worktree = Some(on);
        self.due = Some(0.0);
    }

    pub fn choose(&mut self, choice: Choice) {
        self.choice = Some(choice);
        self.due = Some(0.0);
    }

    /// Whether a file of it is not with the core yet.
    pub fn is_coming(&self) -> bool {
        self.files.iter().any(|file| file.named().is_none())
    }

    /// Empties the box for another machine: its text, and its files as the core here names them. Not while some of it is on
    /// its way, or waits to be sent from here. The files stay written down until [`Self::answered`].
    pub fn hand_over(&mut self) -> Option<(String, Vec<Named>)> {
        if self.is_empty() || !self.is_free() || self.is_going() || self.is_coming() {
            return None;
        }
        let given = (std::mem::take(&mut self.text), self.named().collect());
        self.clear();
        self.answers = true;
        Some(given)
    }

    /// Gives back what the core did not take, before what was written since.
    pub fn restore(&mut self, prompt: &str) {
        self.restores(prompt, Vec::new());
    }

    /// The same, with what it names of pages.
    pub fn restores(&mut self, prompt: &str, points: Vec<PreviewReference>) {
        self.part();
        self.points.follow(&self.text);
        let since = std::mem::take(&mut self.text);
        self.text = if since.is_empty() || prompt.is_empty() {
            format!("{prompt}{since}")
        } else {
            format!("{prompt}\n{since}")
        };
        self.points.before(points, &self.text);
        self.due = Some(0.0);
    }

    pub fn back(&mut self, item: Queued) {
        self.answers = false;
        self.restores(&item.text, points::read(&item.more));
        self.files.extend(item.attachments.into_iter().map(File::known));
    }

    fn drop(&mut self, id: &str) {
        self.queued.retain(|item| item.id != id);
        self.due = Some(0.0);
    }

    /// Puts one that waits in the place of another.
    fn move_to(&mut self, id: &str, place: usize) {
        if let Some(at) = self.queued.iter().position(|item| item.id == id) {
            let item = self.queued.remove(at);
            self.queued.insert(place.min(self.queued.len()), item);
            self.due = Some(0.0);
        }
    }

    /// One that failed holds the others: the person wants them to go now.
    fn go_on(&mut self) {
        self.queued.iter_mut().filter_map(|item| item.request.as_mut()).for_each(|request| request.failed = None);
        self.due = Some(0.0);
    }

    /// Does what the person wants of one that waits.
    pub fn grant(&mut self, wish: Wish) {
        match wish {
            Wish::Change(id) => self.take_back(&id),
            Wish::Before(id, place) => self.move_to(&id, place),
            Wish::Drop(id) => self.drop(&id),
            Wish::Again => self.go_on(),
            Wish::Now => {
                self.now = self.queued.first().map(|item| item.id.clone());
                self.due = Some(0.0);
            }
        }
    }

    pub(super) fn input(&self) -> Option<&Input> {
        Some(&self.base.as_ref()?.value.as_ref()?.input)
    }

    /// What the core has as the choice of a conversation that does not exist yet.
    fn chosen(record: Option<&Record>) -> Option<Choice> {
        let value = record?.value.as_ref()?;
        value.draft.as_ref().and(value.choice.clone()).flatten()
    }

    fn isolated(record: Option<&Record>) -> Option<bool> {
        Some(record?.value.as_ref()?.draft.as_ref()?.worktree)
    }

    /// Nothing of it is worth keeping.
    fn is_bare(&self) -> bool {
        let waits = self.queued.len() + self.leaving.len();
        self.text.is_empty()
            && self.points.all().is_empty()
            && self.early.is_empty()
            && waits == 0
            && self.choice.is_none()
            && self.files.iter().all(|file| file.named().is_none())
    }

    /// Whether the box is not what the core has.
    pub(super) fn changed(&self) -> bool {
        let none = Input::default();
        let kept = self.input().unwrap_or(&none);
        let (choice, worktree) = self.on();
        self.now.is_some()
            || self.whole() != kept.text
            || *choice != Self::chosen(self.base.as_ref())
            || !self.is_bare() && worktree != Self::isolated(self.base.as_ref()) && worktree.is_some()
            || !self.leaving.is_empty()
            || ids(&self.queued) != ids(&kept.queued)
            || failed(&self.queued) != failed(&kept.queued)
            || self.pointed() != kept.more.get(points::FIELD).and_then(Any::as_array).cloned().unwrap_or_default()
            || self.names() != kept.attachments.iter().map(|file| file.asset_id.clone()).collect::<Vec<_>>()
    }

    fn names(&self) -> Vec<String> {
        self.named().map(|file| file.asset_id).collect()
    }

    /// Takes a record. What the person changed here since the last one stays, put together with what changed elsewhere.
    pub(super) fn take(&mut self, record: Record) {
        if self.base.as_ref().is_some_and(|known| known.revision >= record.revision) {
            return;
        }
        let empty = Input::default();
        let names = |files: &[Named]| files.iter().map(|file| file.asset_id.clone()).collect::<Vec<_>>();
        let (before, now) =
            (self.input().unwrap_or(&empty), record.value.as_ref().map_or(&empty, |value| &value.input));
        // What this window wrote down comes back, and the box may have been emptied since: that is the last word.
        let own = |sent: &&Input| sent.text == now.text && names(&sent.attachments) == names(&now.attachments);
        let own = self.sent.as_ref().filter(own);
        let (was, mine) = (own.unwrap_or(before), own.is_some());
        let mut points = self.points.clone();
        let text = if now.text == was.text {
            // Only what goes with it changed elsewhere.
            if points::values(points.all()) == points::values(&points::read(&was.more)) {
                points.clear();
                points.before(points::read(&now.more), &now.text);
            }
            self.text.clone()
        } else if self.text == was.text || now.text.contains(&*self.text) {
            points.clear();
            points.before(points::read(&now.more), &now.text);
            now.text.clone()
        } else if self.text.contains(&now.text) {
            self.text.clone()
        } else {
            let whole = format!("{}\n{}", now.text, self.text);
            points.follow(&self.text);
            points.before(points::read(&now.more), &whole);
            whole
        };
        let queued = self.waiting(&before.queued, &now.queued, own.map(|sent| &*sent.queued));
        if self.names() == names(&was.attachments) {
            let known = self.names();
            let new = now.attachments.iter().filter(|file| !known.contains(&file.asset_id)).cloned().map(File::known);
            let new: Vec<_> = new.collect();
            let kept = names(&now.attachments);
            self.files.retain(|file| file.named().is_none_or(|file| kept.contains(&file.asset_id)));
            self.files.extend(new);
        }
        // What this one is to begin with may have left the box since it was written down.
        if !mine && self.choice == Self::chosen(self.base.as_ref()) {
            self.choice = Self::chosen(Some(&record));
        }
        if !mine && (self.base.is_none() || self.worktree == Self::isolated(self.base.as_ref())) {
            self.worktree = Self::isolated(Some(&record)).or(self.worktree);
        }
        let created = record.value.as_ref().and_then(|value| value.draft.as_ref()?.more.get(CREATED)?.as_i64());
        self.since = created.unwrap_or(self.since);
        (self.text, self.points, self.queued) = (text, points, queued);
        self.base = Some(record);
    }

    /// The whole of what the core is to keep. A box that is empty is nothing.
    pub(super) fn value(&self, shown: Shown) -> Option<Value> {
        let kept = self.base.as_ref().and_then(|record| record.value.clone());
        let attachments = self.named().collect();
        let queued: Vec<_> = self.queued.iter().chain(&self.leaving).cloned().collect();
        if self.is_bare() {
            return None;
        }
        let mut value = kept.unwrap_or_else(|| Value {
            input: Input::default(),
            draft: None,
            choice: None,
            more: Default::default(),
        });
        if let Some(project_id) = shown.draft() {
            let new = || Draft { project_id, worktree: false, incognito: None, more: Default::default() };
            let draft = value.draft.get_or_insert_with(new);
            let (choice, worktree) = self.on();
            draft.worktree = worktree.unwrap_or_default();
            draft.more.insert(CREATED.into(), self.since.into());
            value.choice = Some(choice.clone());
        }
        let paused = value.input.paused && self.leaving.is_empty() && queued.iter().any(|item| failure(item).is_some());
        let mut more = value.input.more;
        more.remove(points::FIELD);
        let points = self.pointed();
        if !points.is_empty() {
            more.insert(points::FIELD.into(), points.into());
        }
        value.input = Input { text: self.whole(), attachments, queued, paused, more };
        Some(value)
    }
}

/// Why a prompt that was sent is still here.
pub fn failure(item: &Queued) -> Option<&str> {
    item.request.as_ref()?.failed.as_deref()
}

pub fn item(text: String, attachments: Vec<Named>) -> Queued {
    Queued {
        id: MessageId::new().to_string(),
        text,
        attachments,
        after_compaction: None,
        choice: None,
        request: None,
        more: Default::default(),
    }
}
