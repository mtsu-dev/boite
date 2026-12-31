//! What becomes of a box when the core answers, and of what waits there.

mod again;
mod devices;
mod disk;
mod known;

use super::{written::item, *};
use crate::{
    files::File,
    said::talk::{Talk, text},
    waiting::Wish,
    words::Words,
};
use api::{
    MessageId, Problem, ProjectId, ThreadId, Time, code,
    composer::{Input, Named, Value},
    messages::{Attachment, Kind},
};
use serde_json::json;
use std::{fs, path::PathBuf};

fn record(key: &Key, revision: u64, text: &str) -> Record {
    let input = Input { text: text.into(), ..Input::default() };
    let value = Value { input, draft: None, choice: None, more: Default::default() };
    Record { key: key.clone(), revision, updated_at: Time(0), value: Some(value), private_mode: None }
}

fn refusal(why: &str) -> Problem {
    Problem { code: code::INVALID_PARAMS, message: why.into(), data: None }
}

/// The core answers what went last from this box.
fn hears(drafts: &mut Drafts, shown: Shown, answer: Result<PutAnswer, Problem>) -> Option<String> {
    let number = drafts.of(shown).sent.as_ref().expect("nothing went").number;
    drafts.kept((shown, number), answer)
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
    hears(&mut drafts, shown, Ok(PutAnswer { accepted: false, record: record(&key, 2, "Another thing") }));
    assert_eq!(drafts.of(shown).text, "Another thing and here");
    let (puts, _) = drafts.due(2.0);
    assert_eq!(puts[0].1.expected_revision, 2);
    let mut kept = record(&key, 3, "");
    kept.value.clone_from(&puts[0].1.value);
    hears(&mut drafts, shown, Ok(PutAnswer { accepted: true, record: kept }));
    assert!(drafts.due(9.0).0.is_empty(), "nothing is left to write down");
}

#[test]
fn what_the_frame_that_broke_had_no_time_to_count_is_written_down_too() {
    let shown = Shown::Thread(ThreadId::new());
    let mut drafts = Drafts::default();
    let key = drafts.missing(shown).unwrap();
    drafts.hear(record(&key, 1, "Half"));
    drafts.of(shown).text.push_str(" a sentence");
    assert!(drafts.due(f64::MAX).0.is_empty(), "nobody said that it was written");
    drafts.leave();
    let (puts, _) = drafts.due(f64::MAX);
    assert_eq!(puts[0].1.value.as_ref().unwrap().input.text, "Half a sentence");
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
    hears(&mut drafts, shown, Err(refusal("Refused")));
    assert_eq!(drafts.of(shown).text, "Look at this\nthen that");
}

#[test]
fn all_that_is_sent_while_the_core_is_away_goes_in_its_order() {
    let (folder, shown) = (Folder::new(), Shown::Thread(ThreadId::new()));
    let mut drafts = folder.next();
    let key = drafts.missing(shown).unwrap();
    drafts.hear(record(&key, 1, ""));
    for text in ["First", "Not that", "Say it better", "Last"] {
        drafts.of(shown).send(item(text.into(), Vec::new()), false);
        assert_eq!(drafts.due(0.0).0.len(), 1);
        assert!(hears(&mut drafts, shown, Err(link::away())).is_none());
        assert_eq!(drafts.of(shown).text, "", "it was sent, as far as the person knows");
    }
    let id = |drafts: &Drafts, at: usize| drafts.get(shown).unwrap().waits(None, Some(&[]))[at].id.clone();
    // The person can still think again.
    let (better, dropped) = (id(&drafts, 2), id(&drafts, 1));
    drafts.of(shown).grant(Wish::Drop(dropped));
    drafts.of(shown).grant(Wish::Change(better));
    assert_eq!(std::mem::take(&mut drafts.of(shown).text), "Say it better");
    let (first, last) = (id(&drafts, 0), id(&drafts, 1));
    let goes = |drafts: &mut Drafts| {
        drafts.again();
        let (mut puts, _) = drafts.due(1.0);
        let value = puts.remove(0).1.value;
        let queued = &value.as_ref().unwrap().input.queued;
        assert_eq!(queued.iter().map(|item| item.id.clone()).collect::<Vec<_>>(), [&*first, &*last]);
        value
    };
    goes(&mut drafts);

    // The window goes before the answer, and the next one has the same to send: the core takes each of them once.
    folder.leaves(&mut drafts);
    let mut drafts = folder.next();
    assert_eq!(drafts.of(shown).text, "");
    let value = goes(&mut drafts);
    let kept = Record { value, ..record(&key, 2, "") };
    hears(&mut drafts, shown, Ok(PutAnswer { accepted: true, record: kept }));
    assert_eq!(waits(&mut drafts, shown), ["First", "Last"]);
    folder.keeps(&mut drafts, 9.0);
    assert!(!folder.has_some());
}

#[test]
fn what_was_taken_back_does_not_go_once_the_window_opens_again() {
    let (folder, shown) = (Folder::new(), Shown::Thread(ThreadId::new()));
    let mut drafts = folder.next();
    let key = drafts.missing(shown).unwrap();
    drafts.hear(record(&key, 1, ""));
    drafts.of(shown).send(item("Not that".into(), Vec::new()), false);
    // The core has it, and the line is cut before its answer.
    let taken = drafts.due(0.0).0.remove(0).1.value;
    hears(&mut drafts, shown, Err(link::away()));
    let id = drafts.of(shown).leaving[0].id.clone();
    drafts.of(shown).grant(Wish::Drop(id));
    folder.leaves(&mut drafts);

    let mut drafts = folder.next();
    drafts.hear(answer(&key, 2, taken, true).unwrap().record);
    assert!(waits(&mut drafts, shown).is_empty());
    assert!(drafts.due(1.0).0.remove(0).1.value.is_none(), "the core hears of it");
}

#[test]
fn what_comes_back_in_the_box_does_not_go_too() {
    let shown = Shown::Thread(ThreadId::new());
    let mut drafts = Drafts::default();
    let key = drafts.missing(shown).unwrap();
    drafts.hear(record(&key, 1, ""));
    drafts.of(shown).send(item("Look".into(), Vec::new()), false);
    let taken = drafts.due(0.0).0.remove(0).1.value;
    hears(&mut drafts, shown, Err(link::away()));
    // It has it already, and refuses the box as it is now.
    drafts.again();
    assert_eq!(drafts.due(1.0).0.remove(0).1.unheard.len(), 1);
    hears(&mut drafts, shown, Err(refusal("Refused")));
    assert_eq!(drafts.of(shown).text, "Look");
    drafts.hear(answer(&key, 2, taken, true).unwrap().record);
    assert!(waits(&mut drafts, shown).is_empty(), "it would be there twice");
}

#[test]
fn the_files_of_an_answer_stay_written_down_until_it_is_taken() {
    let shown = Shown::Thread(ThreadId::new());
    let mut drafts = Drafts::default();
    let key = drafts.missing(shown).unwrap();
    let named = Named { asset_id: "notes".into(), kind: Kind::File, mime_type: "text/plain".into(), name: None };
    drafts.of(shown).files.push(File::known(named));
    assert!(!drafts.of(shown).is_kept(), "the core does not know that it is here");
    drafts.of(shown).typed(0.0);
    let (puts, _) = drafts.due(1.0);
    let mut kept = record(&key, 1, "");
    kept.value.clone_from(&puts[0].1.value);
    hears(&mut drafts, shown, Ok(PutAnswer { accepted: true, record: kept }));
    assert!(drafts.of(shown).is_kept());

    let given = drafts.of(shown).answer();
    assert_eq!(given.attachments.len(), 1);
    assert!(drafts.of(shown).is_empty());
    let (puts, next) = drafts.due(2.0);
    assert!(puts.is_empty() && next.is_none(), "its files are still to be asked for");
    drafts.of(shown).freed(&given.id);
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
    hears(&mut drafts, shown, Ok(PutAnswer { accepted: true, record: record(&key, 2, "Look") }));
    assert_eq!(drafts.of(shown).text, "");
    let (puts, _) = drafts.due(1.0);
    let input = &puts[0].1.value.as_ref().unwrap().input;
    assert_eq!((&*input.text, &*input.queued[0].text), ("", "Look"));
}

#[test]
fn what_was_to_go_at_once_still_does_when_the_core_did_not_take_it() {
    let shown = Shown::Thread(ThreadId::new());
    let mut drafts = Drafts::default();
    let key = drafts.missing(shown).unwrap();
    let urgent = ["Stop, not that", "Nor this"].map(|text| item(text.into(), Vec::new()));
    let id = urgent[0].id.clone();
    let [first, second] = urgent;
    drafts.of(shown).send(first, true);
    let asks = |drafts: &mut Drafts| {
        let (puts, _) = drafts.due(0.0);
        let put = puts[0].1.clone();
        let first = put.value.as_ref().map(|value| value.input.queued[0].id.clone());
        assert!(put.send_now && put.send_now_for == first, "only the first of them can go at once");
        (put.send_now_for.unwrap(), put.value)
    };
    assert_eq!(asks(&mut drafts).0, id);
    // Another device wrote meanwhile, and so did the person.
    drafts.of(shown).send(second, true);
    hears(&mut drafts, shown, Ok(PutAnswer { accepted: false, record: record(&key, 1, "Of the phone") }));
    let (went, value) = asks(&mut drafts);
    assert_eq!(went, id);
    let has = |revision, value: &Option<Value>| Record { value: value.clone(), ..record(&key, revision, "") };
    hears(&mut drafts, shown, Ok(PutAnswer { accepted: true, record: has(2, &value) }));
    // Once it did, what is written next is only kept.
    drafts.of(shown).text.push_str(" and more");
    drafts.of(shown).typed(0.0);
    let (puts, _) = drafts.due(9.0);
    assert!(!puts[0].1.send_now && puts[0].1.send_now_for.is_none());
    hears(&mut drafts, shown, Ok(PutAnswer { accepted: true, record: has(3, &puts[0].1.value) }));

    // One that waits is wanted now, and the connection is cut: by the time the answer would come, then before.
    drafts.of(shown).grant(Wish::Now);
    assert_eq!(asks(&mut drafts).0, id);
    hears(&mut drafts, shown, Err(link::away()));
    drafts.again();
    assert_eq!(asks(&mut drafts).0, id);
    drafts.again();
    assert_eq!(asks(&mut drafts).0, id);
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
    hears(&mut drafts, shown, Ok(PutAnswer { accepted: true, record: kept }));
    let (puts, _) = drafts.due(0.0);
    let queued = &puts[0].1.value.as_ref().unwrap().input.queued;
    assert_eq!(queued.iter().map(|item| &*item.text).collect::<Vec<_>>(), ["First", "Second"]);

    // One of them is dropped before the answer.
    let first = drafts.of(shown).queued[0].id.clone();
    drafts.of(shown).grant(Wish::Drop(first));
    let mut kept = record(&key, 2, "");
    kept.value.clone_from(&puts[0].1.value);
    hears(&mut drafts, shown, Ok(PutAnswer { accepted: true, record: kept }));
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
    hears(drafts, shown, answer(&key, 1, both, true));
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
    hears(&mut drafts, shown, answer(&key, 2, sent.clone(), true));
    assert_eq!(waits(&mut drafts, shown), ["First", "Second"]);
    assert_eq!(drafts.of(shown).text, "");
    assert_eq!(drafts.due(1.0).0[0].1.value.as_ref().unwrap().input.queued.len(), 2, "the core hears of it");

    // The core tells every window before it answers this one.
    let mut drafts = Drafts::default();
    let (key, sent) = put_back(&mut drafts, shown);
    drafts.hear(answer(&key, 2, sent.clone(), true).unwrap().record);
    hears(&mut drafts, shown, answer(&key, 2, sent, true));
    assert_eq!(waits(&mut drafts, shown), ["First", "Second"]);
}

#[test]
fn what_began_before_it_was_put_back_does_not_wait_again() {
    let shown = Shown::Thread(ThreadId::new());
    let mut drafts = Drafts::default();
    let (key, _) = put_back(&mut drafts, shown);
    // Both went meanwhile: the core refuses what this window wrote down.
    hears(&mut drafts, shown, answer(&key, 3, None, false));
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
    hears(&mut drafts, first, answer(&key, 1, value.clone(), true));
    value.as_mut().unwrap().draft.as_mut().unwrap().project_id = there;
    drafts.hear(answer(&key, 2, value, true).unwrap().record);

    let now = drafts.named(first);
    assert_eq!((now.draft(), &*drafts.of(now).text), (Some(there), "Some words"));
    let next = drafts.vacant(here);
    assert!(next != first && next.draft() == Some(here), "what the core has under that name is the other one");

    // What left before that was known is answered by the name it had.
    drafts.of(now).sent = Some(Sent { number: 9, link: 0, revision: 2, input: Input::default(), now: None });
    drafts.kept((first, 9), answer(&key, 2, None, true));
    assert!(!drafts.waits() && drafts.is_vacant(first), "it stays in one place, and the next one can leave");
    drafts.hear(answer(&key, 3, None, true).unwrap().record);
    assert!(drafts.entries().is_empty(), "it was sent from there");
}

#[test]
fn what_leaves_for_a_core_that_is_slow_to_answer_waits_on_the_screen() {
    let (mut drafts, shown) = (Drafts::default(), Shown::Thread(ThreadId::new()));
    let written = drafts.of(shown);
    (written.text, written.asked) = ("Look here".into(), true);
    let item = written.leave();
    written.send(item, false);
    assert_eq!(drafts.due(1.0).0.len(), 1, "it is on its way");

    let said = |talk: Talk| talk.says("one", "user", 0, &[text("Look here")]);
    let at = |status: &str, talk: Talk| talk.turn("one", None, &json!({ "status": status }));
    let (works, rests) = (at("running", Talk::default()).open(), at("done", said(Talk::default())).open());
    let waits = |drafts: &Drafts, open| drafts.get(shown).unwrap().waits(open, None).len();
    assert_eq!([waits(&drafts, Some(&works)), waits(&drafts, Some(&rests)), waits(&drafts, None)], [1, 0, 0]);
    // With no core it does so whatever the agent does, unless it shows as said.
    let alone = |open| drafts.get(shown).unwrap().waits(open, Some(&[])).len();
    assert_eq!([alone(Some(&works)), alone(Some(&rests)), alone(None)], [1, 1, 1]);
    assert!(drafts.going(shown, None).is_empty(), "nothing says that it begins a turn");

    // One for an agent at rest shows as said, until the conversation has it: the same words from before are not it.
    let id = drafts.get(shown).unwrap().leaving[0].id.clone();
    drafts.of(shown).goes(id, Some(rests.messages[0].head.id));
    let written = drafts.get(shown).unwrap();
    assert_eq!([written.going(None).count(), written.going(Some(&rests)).count()], [1, 1]);
    let going = drafts.going(shown, Some(&rests));
    assert_eq!(written.waits(Some(&rests), Some(&going)).len(), 0);
    let again = at("running", said(at("done", said(Talk::default())))).open();
    drafts.of(shown).went[0].after = Some(again.messages[0].head.id);
    let written = drafts.get(shown).unwrap();
    assert_eq!([written.going(Some(&again)).count(), written.waits(Some(&again), None).len()], [0, 0]);
    assert_eq!(written.waits(Some(&again), Some(&[])).len(), 0, "it began, and the line was cut before the answer");
}

/// A message sent once the core was away, after it heard of its words as they were written.
fn cut(drafts: &mut Drafts, shown: Shown) -> (Key, Problem) {
    let key = drafts.missing(shown).unwrap();
    drafts.hear(record(&key, 1, "Look here"));
    let item = drafts.of(shown).leave();
    drafts.of(shown).send(item, false);
    let away = link::away();
    assert_eq!(drafts.due(0.0).0.len(), 1);
    assert!(hears(drafts, shown, Err(away.clone())).is_none(), "the window says itself that the machine is away");
    (key, away)
}

fn left(drafts: &Drafts, shown: Shown) -> Vec<&str> {
    drafts.get(shown).unwrap().waits(None, Some(&[])).iter().map(|item| &*item.text).collect()
}

/// What waits, and what is in the box.
fn stands(drafts: &mut Drafts, shown: Shown) -> (String, String) {
    (left(drafts, shown).join("|"), drafts.of(shown).text.clone())
}

#[test]
fn what_is_sent_while_the_core_is_away_goes_once_it_is_back() {
    let (mut drafts, shown) = (Drafts::default(), Shown::Thread(ThreadId::new()));
    let (key, _) = cut(&mut drafts, shown);
    assert_eq!(stands(&mut drafts, shown), ("Look here".into(), "".into()), "it does not come back");

    // The person is elsewhere when the core comes back.
    drafts.again();
    let (puts, _) = drafts.due(0.0);
    assert_eq!(puts.len(), 1, "it goes, though it is not on screen");
    let value = puts[0].1.value.clone();
    let input = &value.as_ref().unwrap().input;
    assert_eq!((&*input.text, &*input.queued[0].text, puts[0].1.expected_revision), ("", "Look here", 1));

    // It heard, and went away before it could say so.
    hears(&mut drafts, shown, Err(link::away()));
    drafts.again();
    drafts.missing(shown);
    drafts.hear(answer(&key, 2, value, true).unwrap().record);
    assert_eq!(left(&drafts, shown), ["Look here"], "once, and not twice");
}

/// What was sent came back in the box: the core had its words from before, as this window had written them down.
#[test]
fn words_that_the_core_got_as_it_went_away_do_not_come_back() {
    let away = || link::away();
    let writes = || {
        let (mut drafts, shown) = (Drafts::default(), Shown::Thread(ThreadId::new()));
        let key = drafts.missing(shown).unwrap();
        drafts.hear(Record { value: None, ..record(&key, 0, "") });
        drafts.of(shown).text = "Look".into();
        drafts.of(shown).typed(0.0);
        assert_eq!(drafts.due(1.0).0.len(), 1);
        (drafts, shown, key)
    };
    let sends = |drafts: &mut Drafts, shown| {
        let item = drafts.of(shown).leave();
        drafts.of(shown).send(item, false);
        drafts.of(shown).text = "Then that".into();
    };
    let is_right = |drafts: &mut Drafts, shown| {
        assert_eq!(stands(drafts, shown), ("Look".into(), "Then that".into()));
        let input = drafts.due(0.0).0.remove(0).1.value.unwrap().input;
        assert_eq!((&*input.text, input.queued.len()), ("Then that", 1));
    };

    // It got them, and nobody heard that it did.
    let (mut drafts, shown, key) = writes();
    hears(&mut drafts, shown, Err(away()));
    sends(&mut drafts, shown);
    drafts.again();
    drafts.missing(shown);
    drafts.hear(record(&key, 1, "Look"));
    is_right(&mut drafts, shown);

    // They were on their way as it went, and get there once it is back.
    let (mut drafts, shown, key) = writes();
    sends(&mut drafts, shown);
    drafts.again();
    let first = drafts.of(shown).unheard[0].number;
    let next = drafts.due(0.0).0.remove(0).0;
    drafts.kept((shown, first), Ok(PutAnswer { accepted: true, record: record(&key, 1, "Look") }));
    drafts.kept(next, Ok(PutAnswer { accepted: false, record: record(&key, 1, "Look") }));
    is_right(&mut drafts, shown);
}

/// The core had made a conversation of the first by then: the second began another one.
#[test]
fn what_is_sent_while_a_draft_becomes_a_conversation_goes_there() {
    let (mut drafts, draft) = (Drafts::default(), Shown::draft_of(Some(ProjectId::new())));
    let sends = |drafts: &mut Drafts, text: &str| {
        let written = drafts.of(draft);
        (written.text, written.asked) = (text.into(), true);
        let item = written.leave();
        written.send(item, false);
        drafts.due(0.0).0.remove(0).1
    };
    let first = sends(&mut drafts, "First");
    let key = first.key.clone();
    hears(&mut drafts, draft, answer(&key, 1, first.value.clone(), true));
    let second = sends(&mut drafts, "Second");
    assert_eq!(second.expected_revision, 1);

    let thread = ThreadId::new();
    let mut made = record(&Key { section: Section::Inputs, id: thread.to_string() }, 1, "");
    made.value.as_mut().unwrap().input.queued = first.value.unwrap().input.queued;
    drafts.hear(made);
    drafts.hear(Record { value: None, ..record(&key, 2, "") });
    let gone = Record { value: None, ..record(&key, 2, "") };
    hears(&mut drafts, draft, Ok(PutAnswer { accepted: false, record: gone }));
    assert!(drafts.is_vacant(draft), "no other conversation begins");
    assert_eq!(left(&drafts, Shown::Thread(thread)), ["First", "Second"]);
    assert_eq!(drafts.due(0.0).0.len(), 1, "the core is to hear of it there");
}

/// The core made the conversation just before it heard that the second one was deleted: that one went after the first.
#[test]
fn what_is_deleted_as_its_draft_becomes_a_conversation_stays_away() {
    let (mut drafts, draft) = (Drafts::default(), Shown::draft_of(Some(ProjectId::new())));
    let key = drafts.missing(draft).unwrap();
    for text in ["First", "Second"] {
        drafts.of(draft).send(item(text.into(), Vec::new()), false);
    }
    let value = drafts.due(0.0).0.remove(0).1.value;
    hears(&mut drafts, draft, answer(&key, 1, value.clone(), true));
    let second = drafts.of(draft).queued[1].id.clone();
    drafts.of(draft).grant(Wish::Drop(second));
    let thread = ThreadId::new();
    let mut made = record(&Key { section: Section::Inputs, id: thread.to_string() }, 1, "");
    made.value.as_mut().unwrap().input.queued = value.unwrap().input.queued;
    drafts.hear(made);
    let queued = &drafts.of(Shown::Thread(thread)).queued;
    assert_eq!(queued.iter().map(|item| &*item.text).collect::<Vec<_>>(), ["First"]);
}

#[test]
fn each_draft_that_becomes_a_conversation_is_told() {
    let (mut drafts, mut all) = (Drafts::default(), Vec::new());
    for text in ["One", "Other"] {
        let draft = Shown::draft_of(Some(ProjectId::new()));
        let written = drafts.of(draft);
        (written.text, written.asked) = (text.into(), true);
        let item = written.leave();
        written.send(item, false);
        let value = drafts.due(0.0).0.remove(0).1.value;
        drafts.of(draft).text = format!("{text} more");
        all.push((draft, ThreadId::new(), value.unwrap().input.queued));
    }
    for (_, thread, queued) in &all {
        let mut made = record(&Key { section: Section::Inputs, id: thread.to_string() }, 1, "");
        made.value.as_mut().unwrap().input.queued = queued.clone();
        drafts.hear(made);
    }
    let (first, last) = (all[0].1, all[1].1);
    assert_eq!(drafts.begun(|id| id == last), Some((all[1].0, last)), "the other is not known yet");
    assert_eq!(drafts.begun(|_| true), Some((all[0].0, first)));
    assert_eq!(drafts.begun(|_| true), None);
    drafts.goes_on(all[0].0, Shown::Thread(first));
    assert_eq!(stands(&mut drafts, Shown::Thread(first)), ("One".into(), "One more".into()));
    assert_eq!(drafts.due(1.0).0.len(), 1, "the core is to hear of it, on screen or not");
}

#[test]
fn what_waits_for_a_core_that_is_away_can_be_changed_or_dropped() {
    let (mut drafts, shown) = (Drafts::default(), Shown::Thread(ThreadId::new()));
    cut(&mut drafts, shown);
    let id = drafts.of(shown).leaving[0].id.clone();
    drafts.of(shown).due = Some(0.0);
    assert_eq!(drafts.stays(0.0), Some(written::ALONE), "nothing leaves, and the disk has it soon");
    assert!(drafts.stays(written::ALONE).is_none() && !drafts.waits(), "it is asked once");
    drafts.of(shown).grant(Wish::Change(id));
    assert!(left(&drafts, shown).is_empty() && drafts.of(shown).text == "Look here");
    drafts.of(shown).let_go();
    assert_eq!(drafts.of(shown).leaving[0].text, "Look here");

    let id = drafts.of(shown).leaving[0].id.clone();
    drafts.of(shown).grant(Wish::Drop(id));
    assert!(left(&drafts, shown).is_empty());

    let (mut drafts, shown) = (Drafts::default(), Shown::Thread(ThreadId::new()));
    cut(&mut drafts, shown);
    let id = drafts.of(shown).leaving[0].id.clone();
    drafts.of(shown).grant(Wish::Drop(id));
    assert!(left(&drafts, shown).is_empty());
}

#[test]
fn what_is_sent_while_the_core_is_away_is_there_in_the_next_window() {
    let (mut drafts, shown) = (Drafts::default(), Shown::Thread(ThreadId::new()));
    let (key, _) = cut(&mut drafts, shown);
    drafts.of(shown).text = "And there".into();
    drafts.of(shown).typed(0.0);
    assert!(drafts.holds(1.0, true).is_err_and(|due| due.is_some()), "not at each letter");
    let held = drafts.holds(2.0, true).unwrap();
    assert!(drafts.holds(9.0, true).is_err_and(|due| due.is_none()), "nothing changed since");
    let held: Vec<Held> = serde_json::from_str(&serde_json::to_string(&held.held).unwrap()).unwrap();

    let mut next = Drafts::default();
    next.held(held);
    assert_eq!(stands(&mut next, shown), ("Look here".into(), "And there".into()));
    next.hear(record(&key, 1, "Look here"));
    assert_eq!(next.of(shown).text, "And there", "what was sent is in the box no more");
    let value = next.due(0.0).0.remove(0).1.value;
    assert_eq!(value.as_ref().unwrap().input.queued.len(), 1);
    hears(&mut next, shown, answer(&key, 2, value, true));
    assert!(next.holds(3.0, false).unwrap().held.is_empty(), "the core has all of it, which is written down at once");
}

#[test]
fn what_leaves_no_trace_is_not_kept_for_the_next_window() {
    let mut drafts = Drafts::default();
    let written = drafts.of(Shown::Unsent(Unsent::private()));
    (written.text, written.private) = ("Between us".into(), true);
    written.typed(0.0);
    assert!(drafts.holds(9.0, true).is_err_and(|due| due.is_none()));
}

fn picture(id: &str) -> Named {
    Named { asset_id: id.into(), kind: Kind::Image, mime_type: "image/png".into(), name: None }
}

fn pictured(key: &Key, revision: u64, text: &str, pictures: &[&str]) -> Record {
    let mut record = record(key, revision, text);
    record.value.as_mut().unwrap().input.attachments = pictures.iter().map(|id| picture(id)).collect();
    record
}

fn assets(written: &Written) -> Vec<String> {
    written.files.iter().filter_map(File::named).map(|named| named.asset_id).collect()
}

#[test]
fn each_name_means_the_picture_it_meant_on_the_device_where_it_was_written() {
    let shown = Shown::Thread(ThreadId::new());
    let mut drafts = Drafts::default();
    let key = drafts.missing(shown).unwrap();
    drafts.hear(pictured(&key, 1, "[Image 1] a", &["own"]));
    // Another device put a picture before it.
    drafts.hear(pictured(&key, 2, "[Image 1] new [Image 2] a", &["new", "own"]));
    let written = drafts.of(shown);
    assert_eq!((&*written.text, assets(written)), ("[Image 1] new [Image 2] a", vec!["new".into(), "own".into()]));

    // The same, while something was written here.
    let mut drafts = Drafts::default();
    drafts.hear(pictured(&key, 1, "[Image 1] a", &["own"]));
    drafts.of(shown).text = "[Image 1] b".into();
    drafts.hear(pictured(&key, 2, "[Image 1] new [Image 2] a", &["new", "own"]));
    let written = drafts.of(shown);
    assert_eq!(written.text, "[Image 1] new [Image 2] b");
    assert_eq!(assets(written), ["new", "own"]);

    // The other device took the first one out, with its name.
    drafts.of(shown).text = "[Image 1] new [Image 2] a, and more".into();
    let record = pictured(&key, 3, "", &["own"]);
    drafts.of(shown).base = Some(pictured(&key, 2, "[Image 1] new [Image 2] a", &["new", "own"]));
    drafts.hear(record);
    let written = drafts.of(shown);
    assert_eq!((&*written.text, assets(written)), (" new [Image 1] a, and more", vec!["own".into()]));
}

#[test]
fn what_cannot_leave_yet_is_written_down_with_its_own_pictures() {
    let mut drafts = Drafts::default();
    let written = drafts.of(Shown::Thread(ThreadId::new()));
    (written.text, written.files) = ("[Image 1] one".into(), vec![File::known(picture("a"))]);
    let item = written.leave();
    written.hold(&item);
    (written.text, written.files) = ("[Image 1] two".into(), vec![File::known(picture("b"))]);
    assert_eq!(written.whole(), "[Image 1] one\n[Image 2] two");
}

/// The line was cut before the core said where its conversation goes, and another was sent meanwhile: it went after that
/// one, and was in the box as well.
#[test]
fn what_was_to_have_its_conversation_first_waits_once_and_before_what_was_sent_since() {
    let mut drafts = Drafts::default();
    let written = drafts.of(Shown::Thread(ThreadId::new()));
    let first = item("one".into(), Vec::new());
    written.hold(&first);
    written.send_held(item("two".into(), Vec::new()));
    written.send_held(first);
    assert_eq!(written.leaving.iter().map(|item| &*item.text).collect::<Vec<_>>(), ["one", "two"]);
    assert_eq!(written.whole(), "");
}

#[test]
fn a_prompt_that_was_erased_in_the_box_waits_again_when_another_comes_back() {
    let mut drafts = Drafts::default();
    let [from, to, other] = [(); 3].map(|()| Shown::Thread(ThreadId::new()));
    for shown in [to, other] {
        let written = drafts.of(shown);
        written.queued.push(item("First".into(), Vec::new()));
        let id = written.queued[0].id.clone();
        written.grant(Wish::Change(id));
        assert_eq!(written.text, "First");
        written.text.clear();
    }
    let refused = item("Another".into(), vec![picture("a")]);
    drafts.of(other).back(refused);
    assert_eq!((waits(&mut drafts, other), &*drafts.of(other).text), (vec!["First".into()], "Another"));

    let written = drafts.of(from);
    (written.text, written.files) = ("Another".into(), vec![File::known(picture("a"))]);
    drafts.carry(from, to);
    assert_eq!((waits(&mut drafts, to), &*drafts.of(to).text), (vec!["First".into()], "Another"));
}

#[test]
fn a_file_that_is_a_picture_after_all_moves_the_caret_with_the_names() {
    let mut drafts = Drafts::default();
    let written = drafts.of(Shown::Thread(ThreadId::new()));
    written.files.push(File::coming("photo".into(), false));
    written.files.extend((0..9).map(|_| File::coming("image.png".into(), true)));
    written.text = "[Image 9] \u{e9}".into();
    let caret = written.knows(written.files[0].number, true, written.text.len());
    assert_eq!((&*written.text, caret), ("[Image 10] \u{e9} [Image 1] ", written.text.len()));
}

#[test]
fn a_prompt_whose_place_is_gone_is_one_like_any_other() {
    let mut drafts = Drafts::default();
    let written = drafts.of(Shown::Thread(ThreadId::new()));
    let message = MessageId::new();
    for (place, stays) in [(Some(message), true), (None, false)] {
        written.text = "Said better".into();
        let item = written.replace(message);
        written.not_replaced(place, item);
        assert_eq!((written.text.as_str(), written.instead.is_some()), ("Said better", stays));
        written.clear();
        written.instead = None;
    }
}
/// A folder of the window, which goes with this.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!("boite-drafts-{}", ThreadId::new())))
    }

    /// One where nothing can be written: a folder is where the vault first writes the whole.
    fn full(&self) -> PathBuf {
        let folder = self.0.join("full");
        fs::create_dir_all(folder.join("unsent.new.json/in")).unwrap();
        folder.join("unsent.json")
    }

    /// Whether something waits there for the next window.
    fn has_some(&self) -> bool {
        self.unsent().exists()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn what_the_core_does_not_take_is_there_for_the_next_window_until_it_does() {
    let folder = Folder::new();
    let shown = Shown::Thread(ThreadId::new());
    let mut drafts = Drafts::new(&folder.0);
    let key = drafts.missing(shown).unwrap();
    drafts.hear(pictured(&key, 4, "[Image 1] Begun", &["a"]));
    let written = drafts.of(shown);
    written.text = "[Image 1] Begun, then a long [Image 2] thought".into();
    written.files.push(File::known(picture("b")));
    written.send(item("One that was to wait".into(), Vec::new()), false);
    written.typed(0.0);
    drafts.due(1.0);
    hears(&mut drafts, shown, Err(refusal("too much")));
    folder.keeps(&mut drafts, 1.0);

    // This window is gone without a word, and so is the next one, before the core is there.
    drop(folder.next());
    let mut drafts = folder.next();
    let written = drafts.of(shown);
    let whole = "One that was to wait\n[Image 1] Begun, then a long [Image 2] thought";
    assert_eq!((&*written.text, assets(written)), (whole, vec!["a".into(), "b".into()]));
    assert!(waits(&mut drafts, shown).is_empty(), "nothing goes by itself");

    // Somebody wrote there on another device: neither is lost, wherever the person is in this one.
    drafts.again();
    let (puts, _) = drafts.due(1.0);
    assert_eq!((puts.len(), puts[0].1.expected_revision), (1, 4));
    hears(
        &mut drafts,
        shown,
        Ok(PutAnswer { accepted: false, record: pictured(&key, 5, "[Image 1] Elsewhere", &["a"]) }),
    );
    let both = format!("[Image 1] Elsewhere\n{whole}");
    assert_eq!(drafts.of(shown).text, both);
    folder.keeps(&mut drafts, 1.0);
    assert!(folder.has_some());
    let (mut puts, _) = drafts.due(1.0);
    let record = Record { value: puts.remove(0).1.value, ..record(&key, 6, "") };
    hears(&mut drafts, shown, Ok(PutAnswer { accepted: true, record }));
    folder.keeps(&mut drafts, 3.0);
    assert!(!folder.has_some());
    assert!(folder.next().unsent().is_empty());
}

#[test]
fn a_window_that_goes_leaves_no_trace_of_what_is_private_or_deleted() {
    let folder = Folder::new();
    let [private, deleted, own] = [(); 3].map(|()| Shown::Thread(ThreadId::new()));
    let mut drafts = Drafts::new(&folder.0);
    drafts.of(private).private = true;
    for shown in [private, deleted] {
        drafts.missing(shown);
        drafts.of(shown).text = "Between us".into();
        folder.leaves(&mut drafts);
        assert_eq!(folder.has_some(), shown == deleted);
        drafts.due(0.0);
        let data = (shown == deleted).then(|| json!({ "reason": "thread-deleted" }));
        hears(&mut drafts, shown, Err(Problem { data, ..refusal("no") }));
        folder.keeps(&mut drafts, 1.0);
        assert!(!folder.has_some());
    }
    drafts.of(own).text = "Up to the last letter".into();
    folder.leaves(&mut drafts);
    let project = ProjectId::new();
    drafts.missing(Shown::Draft(project));
    drafts.of(Shown::Draft(project)).text = "A conversation to come".into();
    drafts.of(Shown::Draft(project)).typed(0.0);
    drafts.due(1.0);
    hears(&mut drafts, Shown::Draft(project), Err(refusal("no")));
    folder.keeps(&mut drafts, 3.0);
    let mut next = folder.next();
    assert_eq!(next.of(own).text, "Up to the last letter");
    assert_eq!(next.of(Shown::Draft(project)).text, "A conversation to come");
    assert!(next.of(private).is_blank());
}

/// A box that the core has as "Begun", and where this is written since.
fn alone(folder: &Folder, text: &str) -> (Drafts, Shown) {
    let shown = Shown::Thread(ThreadId::new());
    let mut drafts = Drafts::new(&folder.0);
    let key = drafts.missing(shown).unwrap();
    let mut begun = record(&key, 1, "Begun");
    begun.value.as_mut().unwrap().input.more.insert("beganAt".into(), json!(5));
    drafts.hear(begun);
    drafts.of(shown).text = text.into();
    drafts.of(shown).typed(0.0);
    (drafts, shown)
}

#[test]
fn what_a_core_takes_too_long_to_answer_for_is_on_the_disk() {
    let folder = Folder::new();
    let (mut drafts, shown) = alone(&folder, "Begun, then a long thought");
    assert_eq!(drafts.due(1.0).0.len(), 1);
    let next = drafts.due(2.0).1.unwrap();
    assert!((0.1..5.0).contains(&next), "nobody would look before {next}");
    folder.keeps(&mut drafts, 2.0);
    assert!(!folder.has_some(), "it has yet to answer");
    drafts.due(2.0 + next);
    folder.keeps(&mut drafts, 2.0 + next);
    assert_eq!(folder.next().of(shown).text, "Begun, then a long thought");
    // The person goes on, and the core still says nothing.
    drafts.of(shown).text.push_str(" and its end");
    drafts.of(shown).typed(10.0);
    drafts.due(20.0);
    folder.keeps(&mut drafts, 20.0);
    let mut next = folder.next();
    assert_eq!(next.of(shown).text, "Begun, then a long thought and its end");
    assert_eq!(next.of(shown).began(), Some(Time(5)), "no question that came since is what it answers");

    // What is erased does not come back, be it all of it.
    drafts.of(shown).clear();
    drafts.due(30.0);
    folder.keeps(&mut drafts, 30.0);
    assert_eq!(folder.next().of(shown).text, "");
    drafts.of(shown).text = "Begun again".into();
    hears(&mut drafts, shown, Err(refusal("too much")));
    folder.keeps(&mut drafts, 35.0);
    assert!(folder.has_some());
    drafts.of(shown).text = "Begun".into();
    drafts.of(shown).typed(40.0);
    assert!(drafts.due(41.0).0.is_empty());
    folder.keeps(&mut drafts, 41.0);
    assert!(!folder.has_some(), "the core has that already");
}

#[test]
fn what_is_written_before_an_answer_waits_for_the_disk_from_then_on() {
    let folder = Folder::new();
    let (mut drafts, shown) = alone(&folder, "A long thought");
    let (letter, put) = drafts.due(1.0).0.remove(0);
    drafts.of(shown).text.push_str(" and its end");
    drafts.of(shown).typed(1.0);
    let record = Record { value: put.value, ..record(&put.key, 2, "") };
    drafts.kept(letter, Ok(PutAnswer { accepted: true, record }));
    drafts.due(3.5);
    drafts.due(4.5);
    folder.keeps(&mut drafts, 4.5);
    assert_eq!(folder.next().of(shown).text, "A long thought and its end");
}

#[test]
fn a_late_answer_takes_nothing_of_what_went_since() {
    let shown = Shown::Thread(ThreadId::new());
    let mut drafts = Drafts::default();
    let key = drafts.missing(shown).unwrap();
    drafts.of(shown).text = "Look at".into();
    drafts.of(shown).typed(0.0);
    // The core starts: the first one is asked as soon as it is there, and so is the next one.
    let (mut first, _) = drafts.due(1.0);
    drafts.again();
    drafts.of(shown).text.push_str(" that");
    let prompt = drafts.of(shown).leave();
    drafts.of(shown).send(prompt, false);
    let (second, _) = drafts.due(2.0);
    assert_eq!(second.len(), 1);
    let (letter, put) = first.remove(0);
    let kept = Record { value: put.value, ..record(&key, 1, "") };
    drafts.kept(letter, Ok(PutAnswer { accepted: true, record: kept.clone() }));
    assert_eq!(drafts.of(shown).leaving[0].text, "Look at that", "it is still to go");
    assert_eq!(drafts.of(shown).text, "", "it left the box");
    hears(&mut drafts, shown, Ok(PutAnswer { accepted: false, record: kept }));
    let (puts, _) = drafts.due(3.0);
    let input = &puts[0].1.value.as_ref().unwrap().input;
    assert_eq!((puts[0].1.expected_revision, &*input.text, &*input.queued[0].text), (1, "", "Look at that"));
}

#[test]
fn an_answer_to_a_question_is_kept_until_it_is_taken() {
    let folder = Folder::new();
    let (mut drafts, shown) = alone(&folder, "A long answer");
    let given = drafts.of(shown).answer();
    assert!(drafts.of(shown).is_empty());
    // The window is gone before the core says that it has it.
    folder.leaves(&mut drafts);
    assert_eq!(folder.next().of(shown).text, "A long answer");
    drafts.of(shown).freed(&given.id);
    folder.leaves(&mut drafts);
    assert_eq!(folder.next().of(shown).text, "", "it was taken");
}

#[test]
fn what_cannot_be_read_is_set_apart_and_the_rest_comes_back() {
    let folder = Folder::new();
    let words = Words::of("fr");
    let (mut drafts, shown) = alone(&folder, "Up to the last letter");
    folder.leaves(&mut drafts);
    assert!(drafts.trouble(words).is_empty());
    let mut all: Vec<serde_json::Value> = serde_json::from_slice(&fs::read(folder.unsent()).unwrap()).unwrap();
    all.push(json!({ "key": "of a later version" }));
    let whole = serde_json::to_vec(&all).unwrap();
    for (at, bytes) in [(1, &*whole), (2, b"[{")] {
        fs::write(folder.unsent(), bytes).unwrap();
        let mut next = folder.next();
        let place = folder.0.join(format!("unsent.unread-{at}.json"));
        assert_eq!(fs::read(&place).unwrap(), bytes);
        let said = next.trouble(words);
        assert!(said.len() == 1 && said[0].contains(&place.display().to_string()), "{said:?}");
        assert!(folder.next().trouble(words).is_empty(), "it was said");
        assert_eq!(next.of(shown).text, if at == 1 { "Up to the last letter" } else { "" });
    }
}

#[test]
fn a_disk_that_fails_is_told_of_once_and_asked_again() {
    let (folder, words) = (Folder::new(), Words::of("fr"));
    let (mut drafts, shown) = alone(&folder, "Up to the last letter");
    drafts.due(1.0);
    hears(&mut drafts, shown, Err(refusal("no")));
    // Nothing takes the place of this one.
    let new = folder.0.join("unsent.new.json");
    fs::create_dir_all(new.join("full")).unwrap();
    let mut told = Vec::new();
    for at in 1..30 {
        if let Ok(keep) = drafts.holds(f64::from(at), false) {
            assert!(!disk::wait(keep.write(&folder.unsent())));
        }
        told.extend(drafts.trouble(words));
    }
    assert_eq!(told.len(), 1, "{told:?}");
    fs::remove_dir_all(&new).unwrap();
    folder.keeps(&mut drafts, 40.0);
    assert_eq!(drafts.holds(60.0, false).err(), Some(None), "nothing is left to write");
    assert_eq!(folder.next().of(shown).text, "Up to the last letter");
}

/// The app of before had a file of its own for words that the core did not take.
#[test]
fn what_the_app_of_before_left_comes_back_once() {
    let folder = Folder::new();
    let words = Words::of("fr");
    let [shown, emptied] = [(); 2].map(|()| Shown::Thread(ThreadId::new()));
    let waits = |text| serde_json::to_value(item(text, Vec::new())).unwrap();
    let (known, sent) = (waits("Waits there".into()), waits("Sent".into()));
    let mut base = serde_json::to_value(record(&key(shown).unwrap(), 4, "Begun")).unwrap();
    base["value"]["input"]["queued"] = json!([known]);
    let mut value = base["value"].clone();
    value["input"]["text"] = json!("Begun, then a long thought");
    value["input"]["queued"] = json!([known, sent]);
    let went = json!([[4, base["value"]["input"]]]);
    let all = json!([
        { "key": key(shown), "base": base, "value": value, "went": went },
        { "key": key(emptied), "base": record(&key(emptied).unwrap(), 2, "Erased since"), "value": null },
        { "key": "of a later version" },
    ]);
    fs::create_dir_all(&folder.0).unwrap();
    fs::write(folder.old(), all.to_string()).unwrap();
    for is_first in [true, false] {
        let mut next = folder.next();
        assert!(!folder.old().exists());
        assert_eq!(next.trouble(words).len(), usize::from(is_first));
        let written = next.of(shown);
        assert_eq!(written.text, "Begun, then a long thought");
        assert_eq!((&*written.queued[0].text, &*written.leaving[0].text), ("Waits there", "Sent"));
        assert_eq!((written.queued.len(), written.leaving.len()), (1, 1));
        assert!(next.of(emptied).is_blank() && next.of(emptied).changed(), "the core has yet to hear of it");
    }
    assert_eq!(fs::read_to_string(folder.0.join("window-unsaved.unread.json")).unwrap(), all.to_string());
    // One that cannot be read stays, and is told.
    fs::create_dir(folder.old()).unwrap();
    let said = folder.next().trouble(words);
    assert!(said.len() == 1 && said[0].contains("window-unsaved.json"), "{said:?}");
}

fn put(drafts: &mut Drafts, revision: u64, key: &Key) -> Record {
    let value = drafts.due(f64::MAX).0.remove(0).1.value;
    Record { value, ..record(key, revision, "") }
}

#[test]
fn files_given_on_two_devices_are_all_there() {
    let shown = Shown::Thread(ThreadId::new());
    let mut drafts = Drafts::default();
    let key = drafts.missing(shown).unwrap();
    drafts.hear(pictured(&key, 1, "[Image 1] ", &["a"]));
    let written = drafts.of(shown);
    written.files.push(File::known(picture("c")));
    written.text.push_str("[Image 2] ");
    written.typed(0.0);
    put(&mut drafts, 2, &key);
    // Another device was faster.
    let faster = pictured(&key, 2, "[Image 1] [Image 2] ", &["a", "b"]);
    hears(&mut drafts, shown, Ok(PutAnswer { accepted: false, record: faster }));
    let written = drafts.of(shown);
    assert_eq!(
        (&*written.text, assets(written)),
        ("[Image 1] [Image 2] [Image 3] ", ["a", "b", "c"].map(String::from).to_vec())
    );
    // One that was taken out here since does not come back.
    let numbers: Vec<_> = written.files.iter().map(|file| file.number).collect();
    written.take_out(numbers[0], 0);
    drafts.hear(pictured(&key, 3, "[Image 1] [Image 2] too ", &["a", "b"]));
    assert_eq!(assets(drafts.of(shown)), ["b", "c"]);
}

/// It was sent there and taken back while this window waited for an answer: it was taken for one that the person took out
/// here.
#[test]
fn a_file_that_leaves_and_comes_back_is_there() {
    let shown = Shown::Thread(ThreadId::new());
    let mut drafts = Drafts::default();
    let key = drafts.missing(shown).unwrap();
    drafts.hear(pictured(&key, 1, "", &["a"]));
    drafts.of(shown).text = "Here".into();
    drafts.of(shown).typed(0.0);
    put(&mut drafts, 2, &key);
    drafts.hear(record(&key, 2, ""));
    drafts.hear(pictured(&key, 3, "", &["a"]));
    assert_eq!(assets(drafts.of(shown)), ["a"]);
}

#[test]
fn what_waits_and_is_taken_back_before_the_core_has_it_does_not_go() {
    let shown = Shown::Thread(ThreadId::new());
    let mut drafts = Drafts::default();
    let key = drafts.missing(shown).unwrap();
    for (at, wants) in [(1, ""), (3, "Not that")] {
        drafts.of(shown).send(item("Not that".into(), Vec::new()), false);
        let kept = put(&mut drafts, at, &key);
        if wants.is_empty() {
            drafts.of(shown).delete()
        } else {
            drafts.of(shown).cancel()
        }
        hears(&mut drafts, shown, Ok(PutAnswer { accepted: true, record: kept }));
        assert!(waits(&mut drafts, shown).is_empty());
        assert_eq!(drafts.of(shown).text, wants);
        let kept = put(&mut drafts, at + 1, &key);
        assert!(kept.value.as_ref().is_none_or(|value| value.input.queued.is_empty()), "the core hears of it");
        hears(&mut drafts, shown, Ok(PutAnswer { accepted: true, record: kept }));
    }
}

#[test]
fn a_prompt_whose_answer_was_lost_waits_once() {
    let shown = Shown::Thread(ThreadId::new());
    let mut drafts = Drafts::default();
    let key = drafts.missing(shown).unwrap();
    drafts.of(shown).send(item("Go".into(), Vec::new()), false);
    let kept = put(&mut drafts, 1, &key);
    drafts.again();
    drafts.hear(kept);
    assert_eq!(waits(&mut drafts, shown).len(), 1);
    drafts.of(shown).typed(0.0);
    assert!(drafts.due(f64::MAX).0.is_empty(), "the core has it");
}

#[test]
fn a_draft_that_was_emptied_is_no_text_that_cannot_be_read() {
    let folder = Folder::new();
    let mut drafts = Drafts::new(&folder.0);
    let shown = Shown::Unsent(Unsent::new("another".into(), Some(ProjectId::new())));
    let key = drafts.missing(shown).unwrap();
    drafts.of(shown).text = "Sent since".into();
    drafts.of(shown).typed(0.0);
    let kept = put(&mut drafts, 1, &key);
    drafts.of(shown).clear();
    folder.leaves(&mut drafts);
    let mut next = folder.next();
    assert!(next.trouble(Words::of("fr")).is_empty());
    // The core has it after all.
    next.hear(kept);
    assert!(next.entries().is_empty(), "it does not come back");
    assert!(next.due(1.0).0[0].1.value.is_none());
}

#[test]
fn what_is_private_is_given_again_to_a_core_that_forgot_it() {
    let shown = Shown::Thread(ThreadId::new());
    let mut drafts = Drafts::default();
    let key = drafts.missing(shown).unwrap();
    let written = drafts.of(shown);
    (written.private, written.text) = (true, "Between us".into());
    let data = "AAAA".into();
    let mut file = File::coming("a.png".into(), true);
    file.comes(Attachment { kind: Kind::Image, mime_type: "image/png".into(), data, name: None }, true);
    let given = file.gives().unwrap();
    file.keep(picture("private-a"), given.1);
    written.files.push(file);
    written.typed(0.0);
    let mut kept = put(&mut drafts, 7, &key);
    kept.private_mode = Some(true);
    hears(&mut drafts, shown, Ok(PutAnswer { accepted: true, record: kept }));
    // The connection ends, and what the core had for it with that.
    drafts.again();
    let (puts, _) = drafts.due(1.0);
    let input = &puts[0].1.value.as_ref().unwrap().input;
    assert_eq!((puts[0].1.expected_revision, &*input.text, input.attachments.len()), (0, "Between us", 0));
    assert!(drafts.of(shown).files[0].is_ready(), "its picture is given again");

    // One that started again has none of the conversations that leave no trace: the words stay, and that is told.
    let mut drafts = Drafts::default();
    drafts.missing(shown);
    drafts.hear(Record { private_mode: Some(true), ..record(&key, 7, "Between us") });
    drafts.again();
    drafts.due(1.0);
    let gone = Problem { data: Some(json!({ "reason": "thread-deleted" })), ..refusal("deleted") };
    assert!(hears(&mut drafts, shown, Err(gone)).is_some());
    assert_eq!(drafts.of(shown).text, "Between us");

    // One that says so later has all of it again too.
    let mut drafts = Drafts::default();
    drafts.missing(shown);
    drafts.hear(record(&key, 7, "Begun"));
    drafts.of(shown).text.push_str(" here");
    drafts.of(shown).typed(0.0);
    drafts.due(1.0);
    let nothing = Record { value: None, ..record(&key, 0, "") };
    hears(&mut drafts, shown, Ok(PutAnswer { accepted: false, record: nothing }));
    let (puts, _) = drafts.due(1.0);
    assert_eq!((puts[0].1.expected_revision, &*puts[0].1.value.as_ref().unwrap().input.text), (0, "Begun here"));
}

#[test]
fn what_was_erased_before_the_core_had_it_leaves_nothing_to_say() {
    let shown = Shown::Thread(ThreadId::new());
    let mut drafts = Drafts::default();
    let key = drafts.missing(shown).unwrap();
    drafts.of(shown).text = "Erased".into();
    drafts.of(shown).typed(0.0);
    assert_eq!(drafts.due(1.0).0.len(), 1);
    drafts.again();
    drafts.of(shown).clear();
    let (puts, _) = drafts.due(1.0);
    assert!(puts[0].1.value.is_none());
    // It had nothing, and has nothing.
    let nothing = Record { value: None, ..record(&key, 0, "") };
    hears(&mut drafts, shown, Ok(PutAnswer { accepted: true, record: nothing }));
    assert!(drafts.due(f64::MAX).0.is_empty(), "it would be asked without end");
}

/// A picture that weighs that many megabytes.
fn of_weight(megabytes: usize) -> Attachment {
    let data = "AAAA".repeat((megabytes << 20) / 3);
    Attachment { kind: Kind::Image, mime_type: "image/png".into(), data, name: None }
}

/// A picture in the box that was read, and weighs that many megabytes.
fn read_in(written: &mut Written, megabytes: usize) -> u64 {
    let mut file = File::coming("shot.png".into(), true);
    let mut read = crate::files::Read::sent(of_weight(megabytes));
    file.show(&egui::Context::default(), &mut read);
    file.comes(read.file, false);
    let number = file.number;
    written.files.push(file);
    number
}

#[test]
fn pictures_go_once_all_of_them_fit_in_one_prompt() {
    let mut written = Written::default();
    let numbers: Vec<_> = (0..2).map(|_| read_in(&mut written, 4)).collect();
    let Next::Give(files) = written.next() else { panic!("there is room for both") };
    assert_eq!(files.iter().map(|(number, ..)| *number).collect::<Vec<_>>(), numbers);
    // A third one is too much, and a fourth one is still being read: all of them are made to fit at once.
    read_in(&mut written, 4);
    let mut last = File::coming("last.png".into(), true);
    let number = last.number;
    std::mem::swap(&mut last, &mut written.files[0]);
    written.files.push(last);
    assert!(matches!(written.next(), Next::Wait));
    written.files.retain(|file| file.number != number);
    let Next::Lighten(held, room) = written.next() else { panic!("they are too heavy together") };
    assert_eq!((held.len(), room), (3, api::attachments::LARGEST_TURN));
    // Nothing goes until that is done.
    assert!(written.is_coming() && matches!(written.next(), Next::Wait));
    // Those that were given before it stay there, and one that is not there goes with what is cut out all the same.
    let again: Vec<_> = written.files.iter().map(|file| file.again().is_some_and(|file| file.is_ready())).collect();
    assert_eq!(again, [true; 3]);
    // None could be made lighter: they are not tried again, and the core is the one to say so.
    written.files.iter_mut().for_each(|file| file.lightens(None));
    assert!(matches!(written.next(), Next::Give(files) if files.len() == 1));
}

#[test]
fn pictures_that_came_from_elsewhere_are_weighed_first() {
    let mut written = Written::default();
    read_in(&mut written, 1);
    assert!(matches!(written.next(), Next::Give(files) if files.len() == 1));
    let (asset_id, mime_type) = ("one".to_string(), "image/png".to_string());
    let kept = Named { kind: Kind::Image, mime_type, name: None, asset_id };
    written.bring(vec![File::known(kept)]);
    assert!(!written.is_ready() && matches!(written.next(), Next::Wait), "the core has yet to know that it is there");
    written.base = Some(pictured(&Key { section: Section::Inputs, id: String::new() }, 1, "", &["one"]));
    let Next::Weigh(files) = written.next() else { panic!("nobody knows what it weighs") };
    assert_eq!(files, [(written.files[0].number, "one".to_string())]);
    // One that is gone weighs nothing.
    written.files[0].weighed(None);
    assert!(matches!(written.next(), Next::Give(files) if files.is_empty()));

    // The core keeps no box of what leaves no trace: nothing is waited for.
    let mut written = Written { private: true, ..Written::default() };
    read_in(&mut written, 1);
    written.bring(vec![File::known(picture("one"))]);
    assert!(matches!(written.next(), Next::Weigh(files) if files.len() == 1));
}

#[test]
fn a_window_that_goes_gives_its_pictures_as_they_are() {
    let mut drafts = Drafts::default();
    let shown = Shown::Thread(ThreadId::new());
    for _ in 0..3 {
        read_in(drafts.of(shown), 4);
    }
    assert!(matches!(drafts.of(shown).next(), Next::Lighten(..)));
    assert!(drafts.waiting(false).is_empty());
    assert_eq!(drafts.waiting(true), [shown]);
    let written = drafts.of(shown);
    let given = written.gives();
    assert_eq!((given.len(), written.gives().len()), (3, 0));
    let named = |(file, (_, bytes, _)): (&mut File, _)| file.keep(picture("heavy"), bytes);
    written.files.iter_mut().zip(given).for_each(named);
    assert!(!drafts.is_coming(), "the core has them all");
}

#[test]
fn pictures_that_a_box_had_before_the_window_opened_fit_before_they_go() {
    let shown = Shown::Thread(ThreadId::new());
    let mut drafts = Drafts::default();
    let key = drafts.missing(shown).unwrap();
    drafts.hear(pictured(&key, 1, "Both", &["a", "b"]));
    assert!(drafts.of(shown).is_ready(), "two of them always fit");
    drafts.hear(pictured(&key, 2, "All three", &["a", "b", "c"]));
    let written = drafts.of(shown);
    assert!(!written.is_ready());
    let Next::Weigh(files) = written.next() else { panic!("nobody knows what they weigh") };
    assert_eq!(files.len(), 3);
    written.files.iter_mut().for_each(|file| file.weighed(Some(of_weight(4))));
    let Next::Lighten(held, _) = written.next() else { panic!("they are too heavy together") };
    assert_eq!(held.len(), 3);

    // The one that was made lighter is still the same one for the device that has not heard of it.
    let written = drafts.of(shown);
    written.files.iter_mut().for_each(|file| file.lightens((file.is("b")).then(|| of_weight(1))));
    let Next::Give(files) = written.next() else { panic!("they fit") };
    let [(_, bytes, _)] = files[..] else { panic!("the core has the others") };
    written.files[1].keep(picture("lighter"), bytes);
    drafts.hear(pictured(&key, 3, "[Image 1] first, then all three", &["b", "a", "c"]));
    let written = drafts.of(shown);
    assert_eq!(
        (&*written.text, assets(written)),
        ("[Image 1] first, then all three", ["lighter", "a", "c"].map(String::from).to_vec())
    );
    assert!(written.is_ready());
}
