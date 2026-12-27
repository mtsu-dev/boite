//! What becomes of a box when the core answers, and of what waits there.

use super::{written::item, *};
use crate::{files::File, waiting::Wish};
use api::{
    MessageId, Problem, ProjectId, ThreadId, Time, code,
    composer::{Input, Named, Value},
};

fn record(key: &Key, revision: u64, text: &str) -> Record {
    let input = Input { text: text.into(), ..Input::default() };
    let value = Value { input, draft: None, choice: None, more: Default::default() };
    Record { key: key.clone(), revision, updated_at: Time(0), value: Some(value), private_mode: None }
}

fn refusal(why: &str) -> Problem {
    Problem { code: code::INVALID_PARAMS, message: why.into(), data: None }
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
    drafts.kept(shown, Ok(PutAnswer { accepted: false, record: record(&key, 2, "Another thing") }));
    assert_eq!(drafts.of(shown).text, "Another thing\nBegun elsewhere and here");
    let (puts, _) = drafts.due(2.0);
    assert_eq!(puts[0].1.expected_revision, 2);
    let mut kept = record(&key, 3, "");
    kept.value.clone_from(&puts[0].1.value);
    drafts.kept(shown, Ok(PutAnswer { accepted: true, record: kept }));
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
    drafts.kept(shown, Err(refusal("Refused")));
    assert_eq!(drafts.of(shown).text, "Look at this\nthen that");
}

#[test]
fn the_files_of_an_answer_stay_written_down_until_it_is_taken() {
    let shown = Shown::Thread(ThreadId::new());
    let mut drafts = Drafts::default();
    let key = drafts.missing(shown).unwrap();
    let named =
        Named { asset_id: "notes".into(), kind: api::messages::Kind::File, mime_type: "text/plain".into(), name: None };
    drafts.of(shown).files.push(File::known(named));
    assert!(!drafts.of(shown).is_kept(), "the core does not know that it is here");
    drafts.of(shown).typed(0.0);
    let (puts, _) = drafts.due(1.0);
    let mut kept = record(&key, 1, "");
    kept.value.clone_from(&puts[0].1.value);
    drafts.kept(shown, Ok(PutAnswer { accepted: true, record: kept }));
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
    drafts.kept(shown, Ok(PutAnswer { accepted: true, record: record(&key, 2, "Look") }));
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
    drafts.kept(shown, Ok(PutAnswer { accepted: true, record: kept }));
    let (puts, _) = drafts.due(0.0);
    let queued = &puts[0].1.value.as_ref().unwrap().input.queued;
    assert_eq!(queued.iter().map(|item| &*item.text).collect::<Vec<_>>(), ["First", "Second"]);

    // One of them is dropped before the answer.
    let first = drafts.of(shown).queued[0].id.clone();
    drafts.of(shown).grant(Wish::Drop(first));
    let mut kept = record(&key, 2, "");
    kept.value.clone_from(&puts[0].1.value);
    drafts.kept(shown, Ok(PutAnswer { accepted: true, record: kept }));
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

fn answer(key: &Key, revision: u64, value: Option<Value>, accepted: bool) -> Result<PutAnswer, Problem> {
    Ok(PutAnswer { accepted, record: Record { value, ..record(key, revision, "") } })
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

#[test]
fn what_is_written_while_a_prompt_is_replaced_is_for_later() {
    let mut drafts = Drafts::default();
    let written = drafts.of(Shown::Thread(ThreadId::new()));
    written.text = "Said better".into();
    let item = written.replace(MessageId::new());
    written.text = "For later".into();
    written.let_go();
    written.part();
    assert!(written.text == "For later" && !written.is_free(), "Escape has nothing of it to let go of");
    written.replaced(item);
    assert_eq!((&*written.text, &*written.leaving[0].text), ("For later", "Said better"));
}

#[test]
fn the_first_draft_of_a_project_begins_where_another_device_wants() {
    let [here, there] = [(); 2].map(|()| Some(ProjectId::new()));
    let mut drafts = Drafts::default();
    let first = drafts.vacant(here);
    let key = drafts.missing(first).unwrap();
    drafts.of(first).text = "Some words".into();
    drafts.of(first).typed(0.0);
    let mut value = drafts.due(1.0).0.remove(0).1.value;
    drafts.kept(first, answer(&key, 1, value.clone(), true));
    value.as_mut().unwrap().draft.as_mut().unwrap().project_id = there;
    drafts.hear(answer(&key, 2, value, true).unwrap().record);

    let now = drafts.named(first);
    assert_eq!((now.draft(), &*drafts.of(now).text), (Some(there), "Some words"));
    let next = drafts.vacant(here);
    assert!(next != first && next.draft() == Some(here), "what the core has under that name is the other one");
    drafts.hear(answer(&key, 3, None, true).unwrap().record);
    assert!(drafts.entries().is_empty(), "it was sent from there");
}
