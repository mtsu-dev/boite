//! What is written in one box, and what waits there to be sent.

use crate::{app::Shown, files::File, waiting::Wish};
use api::{
    MessageId,
    composer::{Choice, Draft, Input, Named, Queued, Record, Value},
};

/// How long after the last letter it is written down, in seconds.
const PAUSE: f64 = 0.6;

/// The box of one conversation.
#[derive(Default)]
pub struct Written {
    pub text: String,
    /// What the person put aside, to write something else first.
    pub stashed: String,
    pub files: Vec<File>,
    /// What a conversation that does not exist yet will run on, once the person chose.
    pub choice: Option<Choice>,
    /// Whether it begins in a worktree of its own, once that is known.
    pub worktree: Option<bool>,
    /// What waits for the conversation to be free, as the core has it.
    pub queued: Vec<Queued>,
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
    /// What is on its way to the core.
    pub(super) sent: Option<Input>,
}

impl Written {
    pub fn typed(&mut self, now: f64) {
        self.due = Some(now + PAUSE);
    }

    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.files.is_empty()
    }

    /// Whether there is something to send, all of it with the core already.
    pub fn is_ready(&self) -> bool {
        !self.is_empty() && self.files.iter().all(|file| file.named().is_some())
    }

    /// Empties the box: what was in it, to be sent.
    pub fn leave(&mut self) -> Queued {
        let attachments = self.files.drain(..).filter_map(|file| file.named()).collect();
        self.due = Some(0.0);
        item(std::mem::take(&mut self.text).trim().to_string(), attachments)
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

    /// Gives back what the core did not take, before what was written since.
    pub fn restore(&mut self, prompt: &str) {
        let since = std::mem::take(&mut self.text);
        self.text = if since.is_empty() || prompt.is_empty() {
            format!("{prompt}{since}")
        } else {
            format!("{prompt}\n{since}")
        };
        self.due = Some(0.0);
    }

    pub fn back(&mut self, item: Queued) {
        self.files.extend(item.attachments.into_iter().map(File::known));
        self.restore(&item.text);
    }

    /// Takes one that waits back in the box.
    fn take_back(&mut self, id: &str) {
        if let Some(at) = self.queued.iter().position(|item| item.id == id) {
            let item = self.queued.remove(at);
            self.back(item);
        }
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
            && waits == 0
            && self.choice.is_none()
            && self.files.iter().all(|file| file.named().is_none())
    }

    /// Whether the box is not what the core has.
    pub(super) fn changed(&self) -> bool {
        let none = Input::default();
        let kept = self.input().unwrap_or(&none);
        self.now.is_some()
            || self.text != kept.text
            || self.choice != Self::chosen(self.base.as_ref())
            || !self.is_bare() && self.worktree != Self::isolated(self.base.as_ref()) && self.worktree.is_some()
            || !self.leaving.is_empty()
            || ids(&self.queued) != ids(&kept.queued)
            || failed(&self.queued) != failed(&kept.queued)
            || self.names() != kept.attachments.iter().map(|file| file.asset_id.clone()).collect::<Vec<_>>()
    }

    fn names(&self) -> Vec<String> {
        self.files.iter().filter_map(File::named).map(|file| file.asset_id).collect()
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
        let was = self.sent.as_ref().filter(own).unwrap_or(before);
        let text = if now.text == was.text {
            self.text.clone()
        } else if self.text == was.text || now.text.contains(&*self.text) {
            now.text.clone()
        } else if self.text.contains(&now.text) {
            self.text.clone()
        } else {
            format!("{}\n{}", now.text, self.text)
        };
        let queued = self.waiting(&before.queued, &now.queued);
        if self.names() == names(&was.attachments) {
            let known = self.names();
            let new = now.attachments.iter().filter(|file| !known.contains(&file.asset_id)).cloned().map(File::known);
            let new: Vec<_> = new.collect();
            let kept = names(&now.attachments);
            self.files.retain(|file| file.named().is_none_or(|file| kept.contains(&file.asset_id)));
            self.files.extend(new);
        }
        if self.choice == Self::chosen(self.base.as_ref()) {
            self.choice = Self::chosen(Some(&record));
        }
        if self.base.is_none() || self.worktree == Self::isolated(self.base.as_ref()) {
            self.worktree = Self::isolated(Some(&record)).or(self.worktree);
        }
        (self.text, self.queued) = (text, queued);
        self.base = Some(record);
    }

    /// What waits now, with what the person did here to what waited before.
    pub(super) fn waiting(&self, was: &[Queued], now: &[Queued]) -> Vec<Queued> {
        if ids(&self.queued) == ids(was) && failed(&self.queued) == failed(was) {
            return now.to_vec();
        }
        let has = |list: &[Queued], item: &Queued| list.iter().any(|one| one.id == item.id);
        // Those that left were sent. The new ones are after.
        let here = self.queued.iter().filter(|item| has(now, item));
        here.chain(now.iter().filter(|item| !has(was, item) && !has(&self.queued, item))).cloned().collect()
    }

    /// The whole of what the core is to keep. A box that is empty is nothing.
    pub(super) fn value(&self, shown: Shown) -> Option<Value> {
        let kept = self.base.as_ref().and_then(|record| record.value.clone());
        let attachments: Vec<_> = self.files.iter().filter_map(File::named).collect();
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
        if let Shown::Draft(project) = shown {
            let new =
                || Draft { project_id: Some(project), worktree: false, incognito: None, more: Default::default() };
            value.draft.get_or_insert_with(new).worktree = self.worktree.unwrap_or_default();
            value.choice = Some(self.choice.clone());
        }
        let paused = value.input.paused && self.leaving.is_empty() && queued.iter().any(|item| failure(item).is_some());
        value.input = Input { text: self.text.clone(), attachments, queued, paused, more: value.input.more };
        Some(value)
    }
}

fn ids(queued: &[Queued]) -> Vec<&str> {
    queued.iter().map(|item| &*item.id).collect()
}

fn failed(queued: &[Queued]) -> bool {
    queued.iter().any(|item| failure(item).is_some())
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
