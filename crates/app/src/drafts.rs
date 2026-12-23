//! What is written and not sent, in the box of each conversation. The core keeps it, so that a person goes on with it on
//! another device, and it sends what waits for a conversation to be free, whether a window is open or not.

use crate::{app::Shown, files::File, waiting::Wish};
use api::{
    MessageId, ThreadId,
    composer::{Choice, Draft, Input, Key, Named, PutAnswer, PutParams, Queued, Record, Section, Value},
};
use std::collections::{HashMap, HashSet};

/// How long after the last letter it is written down, in seconds.
const PAUSE: f64 = 0.6;

#[derive(Default)]
pub struct Drafts {
    boxes: HashMap<Shown, Written>,
}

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
    leaving: Vec<Queued>,
    /// How many of them are on their way to it.
    gone: usize,
    /// The one that goes in the place of what runs.
    now: Option<String>,
    /// The record this was last the same as.
    base: Option<Record>,
    /// When to write it down.
    due: Option<f64>,
    asked: bool,
    /// What is on its way to the core.
    sent: Option<Input>,
}

/// Where the core keeps the box of what is shown.
fn key(shown: Shown) -> Option<Key> {
    match shown {
        Shown::Nothing | Shown::Activity | Shown::Settings(_) => None,
        Shown::Thread(thread) => Some(Key { section: Section::Inputs, id: thread.to_string() }),
        Shown::Draft(project) => Some(Key { section: Section::Drafts, id: format!("window-{project}") }),
    }
}

fn shown(key: &Key) -> Option<Shown> {
    match key.section {
        Section::Inputs => key.id.parse().ok().map(Shown::Thread),
        Section::Drafts => key.id.strip_prefix("window-")?.parse().ok().map(Shown::Draft),
    }
}

impl Drafts {
    pub fn of(&mut self, shown: Shown) -> &mut Written {
        self.boxes.entry(shown).or_default()
    }

    pub fn get(&self, shown: Shown) -> Option<&Written> {
        self.boxes.get(&shown)
    }

    /// The conversations where something is written and not sent.
    pub fn unsent(&self) -> HashSet<ThreadId> {
        let written = self.boxes.iter().filter(|(_, written)| !written.is_empty());
        written.filter_map(|(shown, _)| if let Shown::Thread(id) = shown { Some(*id) } else { None }).collect()
    }

    /// Takes what was written before there was a project to the first one there is.
    pub fn carry(&mut self, to: Shown) {
        if let Some(Written { text, files, choice, .. }) = self.boxes.remove(&Shown::Nothing) {
            let written = self.of(to);
            written.choice = choice.or(written.choice.take());
            written.restore(&text);
            written.files.extend(files);
        }
    }

    /// The record to ask for, the first time a box is seen.
    pub fn missing(&mut self, shown: Shown) -> Option<Key> {
        let key = key(shown)?;
        (!std::mem::replace(&mut self.of(shown).asked, true)).then_some(key)
    }

    /// The core is new, or was away: what it has may be older or newer than this.
    pub fn again(&mut self) {
        for written in self.boxes.values_mut() {
            (written.asked, written.sent) = (false, None);
            written.due = written.changed().then_some(0.0);
        }
    }

    /// What is to be written down now, and in how many seconds something else will be.
    pub fn due(&mut self, now: f64) -> (Vec<(Shown, PutParams)>, Option<f64>) {
        let mut puts = Vec::new();
        for (shown, written) in &mut self.boxes {
            if written.due.is_some_and(|due| due <= now) && written.sent.is_none() && written.asked {
                written.due = None;
                let Some(key) = key(*shown).filter(|_| written.changed()) else {
                    continue;
                };
                let expected_revision = written.base.as_ref().map_or(0, |record| record.revision);
                let value = written.value(*shown);
                written.sent = Some(value.as_ref().map(|value| value.input.clone()).unwrap_or_default());
                written.gone = written.leaving.len();
                let (send_now, send_now_for) = (written.now.is_some(), written.now.take());
                puts.push((*shown, PutParams { key, value, expected_revision, send_now, send_now_for }));
            }
        }
        let next = self.boxes.values().filter(|written| written.sent.is_none()).filter_map(|written| written.due);
        (puts, next.min_by(f64::total_cmp).map(|due| due - now))
    }

    /// A record as the core has it now.
    pub fn hear(&mut self, record: Record) {
        if let Some(shown) = shown(&record.key) {
            self.of(shown).take(record);
        }
    }

    /// What became of a box that was written down. A refusal means that another device was faster.
    pub fn kept(&mut self, shown: Shown, answer: Option<PutAnswer>) {
        let written = self.of(shown);
        match answer {
            Some(PutAnswer { accepted, record }) => {
                if accepted {
                    written.leaving.drain(..written.gone);
                }
                written.take(record);
                written.due = written.changed().then_some(0.0);
            }
            None => {
                let back = std::mem::take(&mut written.leaving);
                back.into_iter().for_each(|item| written.back(item));
            }
        }
        written.sent = None;
    }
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

    fn input(&self) -> Option<&Input> {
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
    fn changed(&self) -> bool {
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
    fn take(&mut self, record: Record) {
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
    fn waiting(&self, was: &[Queued], now: &[Queued]) -> Vec<Queued> {
        if ids(&self.queued) == ids(was) && failed(&self.queued) == failed(was) {
            return now.to_vec();
        }
        let has = |list: &[Queued], item: &Queued| list.iter().any(|one| one.id == item.id);
        // Those that left were sent. The new ones are after.
        let here = self.queued.iter().filter(|item| has(now, item));
        here.chain(now.iter().filter(|item| !has(was, item) && !has(&self.queued, item))).cloned().collect()
    }

    /// The whole of what the core is to keep. A box that is empty is nothing.
    fn value(&self, shown: Shown) -> Option<Value> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use api::{ThreadId, Time};

    fn record(key: &Key, revision: u64, text: &str) -> Record {
        let input = Input { text: text.into(), ..Input::default() };
        let value = Value { input, draft: None, choice: None, more: Default::default() };
        Record { key: key.clone(), revision, updated_at: Time(0), value: Some(value) }
    }

    #[test]
    fn what_is_written_on_two_devices_is_put_together() {
        let shown = Shown::Thread(ThreadId::new());
        let mut drafts = Drafts::default();
        let key = drafts.missing(shown).unwrap();
        assert!(drafts.missing(shown).is_none(), "it is asked for once");
        drafts.hear(record(&key, 1, "Begun elsewhere"));
        assert_eq!(drafts.of(shown).text, "Begun elsewhere");

        drafts.of(shown).text.push_str(" and here");
        drafts.of(shown).typed(1.0);
        assert!(drafts.due(1.1).0.is_empty(), "not at each letter");
        let (puts, _) = drafts.due(2.0);
        assert_eq!((puts[0].1.expected_revision, puts.len()), (1, 1));

        // Another device wrote meanwhile: the core gives that instead.
        drafts.kept(shown, Some(PutAnswer { accepted: false, record: record(&key, 2, "Another thing") }));
        assert_eq!(drafts.of(shown).text, "Another thing\nBegun elsewhere and here");
        let (puts, _) = drafts.due(2.0);
        assert_eq!(puts[0].1.expected_revision, 2);
        let mut kept = record(&key, 3, "");
        kept.value.clone_from(&puts[0].1.value);
        drafts.kept(shown, Some(PutAnswer { accepted: true, record: kept }));
        assert!(drafts.due(9.0).0.is_empty(), "nothing is left to write down");
    }

    #[test]
    fn what_is_sent_leaves_the_box_and_comes_back_when_nobody_took_it() {
        let shown = Shown::Thread(ThreadId::new());
        let mut drafts = Drafts::default();
        drafts.missing(shown);
        let written = drafts.of(shown);
        written.text = " Look at this ".into();
        assert!(written.is_ready());
        let item = written.leave();
        written.send(item, false);
        assert!(!written.is_ready());
        let (puts, _) = drafts.due(0.0);
        assert_eq!(puts[0].1.value.as_ref().unwrap().input.queued[0].text, "Look at this");
        drafts.of(shown).text = "then that".into();
        drafts.kept(shown, None);
        assert_eq!(drafts.of(shown).text, "Look at this\nthen that");
    }

    #[test]
    fn what_is_sent_as_it_is_written_down_does_not_come_back() {
        let shown = Shown::Thread(ThreadId::new());
        let mut drafts = Drafts::default();
        let key = drafts.missing(shown).unwrap();
        drafts.hear(record(&key, 1, ""));
        drafts.of(shown).text = "Look".into();
        drafts.of(shown).typed(0.0);
        let (puts, _) = drafts.due(1.0);
        assert_eq!(puts.len(), 1);
        let item = drafts.of(shown).leave();
        drafts.of(shown).send(item, false);
        drafts.hear(record(&key, 2, "Look"));
        assert_eq!(drafts.of(shown).text, "", "it left the box");
        drafts.kept(shown, Some(PutAnswer { accepted: true, record: record(&key, 2, "Look") }));
        assert_eq!(drafts.of(shown).text, "");
        let (puts, _) = drafts.due(1.0);
        let input = &puts[0].1.value.as_ref().unwrap().input;
        assert_eq!((&*input.text, &*input.queued[0].text), ("", "Look"));
    }

    #[test]
    fn what_is_sent_while_another_is_on_its_way_goes_after_it() {
        let shown = Shown::Thread(ThreadId::new());
        let mut drafts = Drafts::default();
        let key = drafts.missing(shown).unwrap();
        drafts.of(shown).send(item("First".into(), Vec::new()), true);
        let (puts, _) = drafts.due(0.0);
        drafts.of(shown).send(item("Second".into(), Vec::new()), false);
        let mut kept = record(&key, 1, "");
        kept.value.clone_from(&puts[0].1.value);
        drafts.kept(shown, Some(PutAnswer { accepted: true, record: kept }));
        let (puts, _) = drafts.due(0.0);
        let queued = &puts[0].1.value.as_ref().unwrap().input.queued;
        assert_eq!(queued.iter().map(|item| &*item.text).collect::<Vec<_>>(), ["First", "Second"]);

        // One of them is dropped before the answer.
        let first = drafts.of(shown).queued[0].id.clone();
        drafts.of(shown).grant(Wish::Drop(first));
        let mut kept = record(&key, 2, "");
        kept.value.clone_from(&puts[0].1.value);
        drafts.kept(shown, Some(PutAnswer { accepted: true, record: kept }));
        assert_eq!(drafts.of(shown).queued[0].text, "Second");
        assert_eq!(drafts.due(0.0).0.len(), 1, "the core hears of it");
    }
}
