//! What is written and not sent, in the box of each conversation. The core keeps it, so that a person goes on with it on
//! another device, and it sends what waits for a conversation to be free, whether a window is open or not.

mod written;

pub use written::{Written, failure};

use crate::app::Shown;
use api::{
    ThreadId,
    composer::{Key, PutAnswer, PutParams, Record, Section},
};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct Drafts {
    boxes: HashMap<Shown, Written>,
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

#[cfg(test)]
mod tests {
    use super::{written::item, *};
    use crate::waiting::Wish;
    use api::{
        ThreadId, Time,
        composer::{Input, Value},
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
