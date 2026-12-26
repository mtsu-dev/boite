//! What is written and not sent, in the box of each conversation. The core keeps it, so that a person goes on with it on
//! another device, and it sends what waits for a conversation to be free, whether a window is open or not.

mod queue;
mod rows;
mod written;

pub use rows::{Entry, LINE, Wish, loose, of, row};
pub use written::{Instead, Written, failure};

use crate::app::Shown;
use api::{
    MessageId, ProjectId, ThreadId,
    composer::{Key, PutAnswer, PutParams, Record, Section},
};
use std::collections::{HashMap, HashSet};

/// A conversation that is not sent yet, besides the first one of each project.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Unsent {
    /// What the core knows it by.
    id: &'static str,
    /// None has a folder of its own, made when it begins.
    pub project: Option<ProjectId>,
    /// Nothing of it is kept.
    pub incognito: bool,
}

impl Unsent {
    /// The first of those that have no project.
    pub const ANYWHERE: Self = Self { id: "window-drafts", project: None, incognito: false };

    /// A person writes few of them, and each is known as long as the window is open.
    fn new(id: String, project: Option<ProjectId>) -> Self {
        Self { id: id.leak(), project, incognito: false }
    }

    pub fn private() -> Self {
        Self { incognito: true, ..Self::new(MessageId::new().to_string(), None) }
    }
}

#[derive(Default)]
pub struct Drafts {
    boxes: HashMap<Shown, Written>,
}

/// Where the core keeps the box of what is shown.
fn key(shown: Shown) -> Option<Key> {
    match shown {
        Shown::Nothing | Shown::Activity | Shown::Incidents | Shown::Settings(_) => None,
        Shown::Thread(thread) => Some(Key { section: Section::Inputs, id: thread.to_string() }),
        Shown::Draft(project) => Some(Key { section: Section::Drafts, id: format!("window-{project}") }),
        Shown::Unsent(draft) => (!draft.incognito).then(|| Key { section: Section::Drafts, id: draft.id.into() }),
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

    /// Whose box this record is. One of a draft nobody knows here, and that is empty, is of none.
    fn place(&mut self, record: &Record) -> Option<Shown> {
        let id = &record.key.id;
        if record.key.section == Section::Inputs {
            return id.parse().ok().map(Shown::Thread);
        }
        if let Some(project) = id.strip_prefix("window-").and_then(|id| id.parse().ok()) {
            return Some(Shown::Draft(project));
        }
        let known = self.boxes.keys().copied().find(|shown| matches!(shown, Shown::Unsent(draft) if draft.id == id));
        let Some(draft) = record.value.as_ref().and_then(|value| value.draft.as_ref()) else {
            return known;
        };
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

    pub fn is_vacant(&self, shown: Shown) -> bool {
        self.get(shown).is_none_or(Written::is_vacant)
    }

    /// A draft of this project where nothing is written: its first one, or another.
    pub fn vacant(&self, project: Option<ProjectId>) -> Shown {
        let first = Shown::draft_of(project);
        if self.is_vacant(first) {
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
        left.clear();
        let written = self.of(to);
        written.choice = choice.or(written.choice.take());
        written.restore(&text);
        written.files.extend(files);
        written.typed(0.0);
    }

    pub fn forget(&mut self, shown: Shown) {
        self.boxes.remove(&shown);
    }

    /// Where the file of this number is by now.
    pub fn holding(&mut self, number: u64) -> Option<&mut Written> {
        self.boxes.values_mut().find(|written| written.files.iter().any(|file| file.number == number))
    }

    /// The record to ask for, the first time a box is seen.
    pub fn missing(&mut self, shown: Shown) -> Option<Key> {
        let key = key(shown)?;
        (!std::mem::replace(&mut self.of(shown).asked, true)).then_some(key)
    }

    /// The core is new, or was away: what it has may be older or newer than this.
    pub fn again(&mut self) {
        for written in self.boxes.values_mut() {
            (written.asked, written.sent, written.answers) = (false, None, false);
            written.due = written.changed().then_some(0.0);
        }
    }

    /// What is to be written down now, and in how many seconds something else will be.
    pub fn due(&mut self, now: f64) -> (Vec<(Shown, PutParams)>, Option<f64>) {
        let mut puts = Vec::new();
        for (shown, written) in self.boxes.iter_mut().filter(|(_, written)| !written.answers) {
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
        let next = self
            .boxes
            .values()
            .filter(|written| written.sent.is_none() && !written.answers)
            .filter_map(|written| written.due);
        (puts, next.min_by(f64::total_cmp).map(|due| due - now))
    }

    /// A record as the core has it now.
    pub fn hear(&mut self, record: Record) {
        if let Some(shown) = self.place(&record) {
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
                } else if let Some(sent) = &mut written.sent {
                    // What was to wait there never did: the core has what it had.
                    sent.queued = written
                        .base
                        .as_ref()
                        .and_then(|record| record.value.as_ref())
                        .map_or_else(Vec::new, |value| value.input.queued.clone());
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

#[cfg(test)]
mod tests {
    use super::{written::item, *};
    use crate::{files::File, waiting::Wish};
    use api::{
        ThreadId, Time,
        composer::{Input, Named, Value},
    };

    fn record(key: &Key, revision: u64, text: &str) -> Record {
        let input = Input { text: text.into(), ..Input::default() };
        let value = Value { input, draft: None, choice: None, more: Default::default() };
        Record { key: key.clone(), revision, updated_at: Time(0), value: Some(value), private_mode: None }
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
    fn the_files_of_an_answer_stay_written_down_until_it_is_taken() {
        let shown = Shown::Thread(ThreadId::new());
        let mut drafts = Drafts::default();
        let key = drafts.missing(shown).unwrap();
        let named = Named {
            asset_id: "notes".into(),
            kind: api::messages::Kind::File,
            mime_type: "text/plain".into(),
            name: None,
        };
        drafts.of(shown).files.push(File::known(named));
        assert!(!drafts.of(shown).is_kept(), "the core does not know that it is here");
        drafts.of(shown).typed(0.0);
        let (puts, _) = drafts.due(1.0);
        let mut kept = record(&key, 1, "");
        kept.value.clone_from(&puts[0].1.value);
        drafts.kept(shown, Some(PutAnswer { accepted: true, record: kept }));
        assert!(drafts.of(shown).is_kept());

        assert_eq!(drafts.of(shown).answer().attachments.len(), 1);
        assert!(drafts.of(shown).is_empty());
        let (puts, next) = drafts.due(2.0);
        assert!(puts.is_empty() && next.is_none(), "its files are still to be asked for");
        drafts.of(shown).answered();
        let (puts, _) = drafts.due(2.0);
        assert!(puts[0].1.value.is_none());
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

    /// Two that wait, of which the second is taken in the box, written down so, and put back before the core answers.
    fn put_back(drafts: &mut Drafts, shown: Shown) -> (Key, Option<Value>) {
        let key = drafts.missing(shown).unwrap();
        for text in ["First", "Second"] {
            drafts.of(shown).send(item(text.into(), Vec::new()), false);
        }
        let (puts, _) = drafts.due(0.0);
        let both = puts[0].1.value.clone();
        drafts.kept(shown, answer(&key, 1, both, true));
        let second = drafts.of(shown).queued[1].id.clone();
        drafts.of(shown).grant(Wish::Change(second));
        drafts.of(shown).typed(0.0);
        let (puts, _) = drafts.due(1.0);
        assert_eq!(puts[0].1.value.as_ref().unwrap().input.text, "Second");
        drafts.of(shown).let_go();
        (key, puts[0].1.value.clone())
    }

    fn answer(key: &Key, revision: u64, value: Option<Value>, accepted: bool) -> Option<PutAnswer> {
        Some(PutAnswer { accepted, record: Record { value, ..record(key, revision, "") } })
    }

    fn waits(drafts: &mut Drafts, shown: Shown) -> Vec<String> {
        drafts.of(shown).queued.iter().map(|item| item.text.clone()).collect()
    }

    #[test]
    fn what_goes_back_to_wait_before_the_answer_is_not_lost() {
        let shown = Shown::Thread(ThreadId::new());
        let mut drafts = Drafts::default();
        let (key, sent) = put_back(&mut drafts, shown);
        drafts.kept(shown, answer(&key, 2, sent.clone(), true));
        assert_eq!(waits(&mut drafts, shown), ["First", "Second"]);
        assert_eq!(drafts.of(shown).text, "");
        assert_eq!(drafts.due(1.0).0[0].1.value.as_ref().unwrap().input.queued.len(), 2, "the core hears of it");

        // The core tells every window before it answers this one.
        let mut drafts = Drafts::default();
        let (key, sent) = put_back(&mut drafts, shown);
        drafts.hear(answer(&key, 2, sent.clone(), true).unwrap().record);
        drafts.kept(shown, answer(&key, 2, sent, true));
        assert_eq!(waits(&mut drafts, shown), ["First", "Second"]);
    }

    #[test]
    fn what_began_before_it_was_put_back_does_not_wait_again() {
        let shown = Shown::Thread(ThreadId::new());
        let mut drafts = Drafts::default();
        let (key, _) = put_back(&mut drafts, shown);
        // Both went meanwhile: the core refuses what this window wrote down.
        drafts.kept(shown, answer(&key, 3, None, false));
        assert!(waits(&mut drafts, shown).is_empty());
    }
}
