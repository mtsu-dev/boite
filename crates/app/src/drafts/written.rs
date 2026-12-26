//! What is written in one box, and what waits there to be sent.

use super::queue::{failed, ids};
use crate::{app::Shown, files::File, waiting::Wish};
use api::{
    MessageId, Time,
    composer::{Choice, Draft, Input, Named, Queued, Record, Value},
    messages::Kind,
};

/// How long after the last letter it is written down, in seconds.
const PAUSE: f64 = 0.6;
/// Where a draft says when it was begun.
const CREATED: &str = "createdAt";

/// What the box holds in the place of something else, until it is sent or let go of.
pub enum Instead {
    /// A prompt of the conversation, and whether it is being replaced.
    Sent(MessageId, bool),
    /// One that waited, as it was, and its place among the others.
    Waiting(usize, Box<Queued>),
}

/// The box of one conversation.
#[derive(Default)]
pub struct Written {
    pub text: String,
    /// What the person put aside, to write something else first.
    pub stashed: String,
    pub files: Vec<File>,
    pub instead: Option<Instead>,
    /// What a conversation that does not exist yet will run on, once the person chose.
    pub choice: Option<Choice>,
    /// Whether it begins in a worktree of its own, once that is known.
    pub worktree: Option<bool>,
    /// What waits for the conversation to be free, as the core has it.
    pub queued: Vec<Queued>,
    /// Sent before anyone knew the agents: the core has it as if it were in the box still, should the window close.
    early: Vec<Queued>,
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
    /// An answer took what was here: the core gives its files only as long as they are written down.
    pub(super) answers: bool,
}

impl Written {
    pub fn typed(&mut self, now: f64) {
        self.due = Some(now + PAUSE);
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
        self.text.trim().is_empty() && self.files.is_empty()
    }

    /// Whether nothing waits here and nothing is replaced.
    pub fn is_free(&self) -> bool {
        self.queued.is_empty() && self.leaving.is_empty() && self.instead.is_none()
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.files.clear();
        (self.instead, self.since) = (None, 0);
        self.due = Some(0.0);
    }

    /// Leaves what is being changed as it was.
    pub fn let_go(&mut self) {
        let instead = self.instead.take();
        self.clear();
        if let Some(Instead::Waiting(at, item)) = instead {
            self.queued.insert(at.min(self.queued.len()), *item);
        }
    }

    pub fn has_pictures(&self) -> bool {
        self.files.iter().filter_map(File::named).any(|file| file.kind == Kind::Image)
    }

    /// Whether there is something to send, all of it with the core already.
    pub fn is_ready(&self) -> bool {
        !self.is_empty() && self.files.iter().all(|file| file.named().is_some())
    }

    /// Empties the box: what was in it, to be sent.
    pub fn leave(&mut self) -> Queued {
        let attachments = self.files.drain(..).filter_map(|file| file.named()).collect();
        (self.due, self.instead) = (Some(0.0), None);
        item(std::mem::take(&mut self.text).trim().to_string(), attachments)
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

    /// Keeps what was sent and cannot go yet with what is written down.
    pub fn hold(&mut self, item: Queued) {
        self.early.push(item);
        self.due = Some(0.0);
    }

    /// It goes, or comes back in the box.
    pub fn freed(&mut self) {
        self.early.clear();
        self.due = Some(0.0);
    }

    /// The text to write down.
    fn whole(&self) -> String {
        let texts = self.early.iter().map(|item| &*item.text).chain([&*self.text]);
        texts.filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n")
    }

    /// The files to write down.
    fn named(&self) -> impl Iterator<Item = Named> {
        let early = self.early.iter().flat_map(|item| item.attachments.iter().cloned());
        early.chain(self.files.iter().filter_map(File::named))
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
        self.answers = false;
        self.files.extend(item.attachments.into_iter().map(File::known));
        self.restore(&item.text);
    }

    /// Takes one that waits back in the box.
    fn take_back(&mut self, id: &str) {
        if let Some(at) = self.queued.iter().position(|item| item.id == id) {
            let (item, blank) = (self.queued.remove(at), self.is_empty());
            let kept = Box::new(item.clone());
            self.back(item);
            self.instead = blank.then_some(Instead::Waiting(at, kept)).or(self.instead.take());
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
            && self.early.is_empty()
            && waits == 0
            && self.choice.is_none()
            && self.files.iter().all(|file| file.named().is_none())
    }

    /// Whether the box is not what the core has.
    pub(super) fn changed(&self) -> bool {
        let none = Input::default();
        let kept = self.input().unwrap_or(&none);
        self.now.is_some()
            || self.whole() != kept.text
            || self.choice != Self::chosen(self.base.as_ref())
            || !self.is_bare() && self.worktree != Self::isolated(self.base.as_ref()) && self.worktree.is_some()
            || !self.leaving.is_empty()
            || ids(&self.queued) != ids(&kept.queued)
            || failed(&self.queued) != failed(&kept.queued)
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
        let was = own.unwrap_or(before);
        let text = if now.text == was.text {
            self.text.clone()
        } else if self.text == was.text || now.text.contains(&*self.text) {
            now.text.clone()
        } else if self.text.contains(&now.text) {
            self.text.clone()
        } else {
            format!("{}\n{}", now.text, self.text)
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
        if self.choice == Self::chosen(self.base.as_ref()) {
            self.choice = Self::chosen(Some(&record));
        }
        if self.base.is_none() || self.worktree == Self::isolated(self.base.as_ref()) {
            self.worktree = Self::isolated(Some(&record)).or(self.worktree);
        }
        let created = record.value.as_ref().and_then(|value| value.draft.as_ref()?.more.get(CREATED)?.as_i64());
        self.since = created.unwrap_or(self.since);
        (self.text, self.queued) = (text, queued);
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
            draft.worktree = self.worktree.unwrap_or_default();
            draft.more.insert(CREATED.into(), self.since.into());
            value.choice = Some(self.choice.clone());
        }
        let paused = value.input.paused && self.leaving.is_empty() && queued.iter().any(|item| failure(item).is_some());
        value.input = Input { text: self.whole(), attachments, queued, paused, more: value.input.more };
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
