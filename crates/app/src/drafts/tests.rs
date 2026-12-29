//! What becomes of a box when the core answers, and of what waits there.

use super::{written::item, *};
use crate::{
    files::File,
    said::talk::{Talk, text},
    waiting::Wish,
};
use api::{
    MessageId, Problem, ProjectId, ThreadId, Time, code,
    composer::{Input, Named, Value},
};
use serde_json::json;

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

    // What left before that was known is answered by the name it had.
    drafts.of(now).sent = Some(Input::default());
    drafts.kept(first, answer(&key, 2, None, true));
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
    let waits = |drafts: &Drafts, open| drafts.get(shown).unwrap().waits(open, false).len();
    assert_eq!([waits(&drafts, Some(&works)), waits(&drafts, Some(&rests)), waits(&drafts, None)], [1, 0, 0]);
    assert_eq!(drafts.get(shown).unwrap().waits(Some(&rests), true).len(), 1, "the core is away");
    assert!(drafts.going(shown, None).is_empty(), "nothing says that it begins a turn");

    // One for an agent at rest shows as said, until the conversation has it: the same words from before are not it.
    let id = drafts.get(shown).unwrap().leaving[0].id.clone();
    drafts.of(shown).goes(id, Some(rests.messages[0].head.id));
    let written = drafts.get(shown).unwrap();
    assert_eq!([written.going(None).count(), written.going(Some(&rests)).count()], [1, 1]);
    let again = at("running", said(at("done", said(Talk::default())))).open();
    drafts.of(shown).went[0].after = Some(again.messages[0].head.id);
    let written = drafts.get(shown).unwrap();
    assert_eq!([written.going(Some(&again)).count(), written.waits(Some(&again), false).len()], [0, 0]);
}

/// A message sent once the core was away, after it heard of its words as they were written.
fn cut(drafts: &mut Drafts, shown: Shown) -> (Key, Problem) {
    let key = drafts.missing(shown).unwrap();
    drafts.hear(record(&key, 1, "Look here"));
    let item = drafts.of(shown).leave();
    drafts.of(shown).send(item, false);
    let away = Problem { code: code::UNAVAILABLE, ..refusal("Closed") };
    assert_eq!(drafts.due(0.0).0.len(), 1);
    assert!(drafts.kept(shown, Err(away.clone())).is_none(), "the window says itself that the machine is away");
    (key, away)
}

fn left(drafts: &Drafts, shown: Shown) -> Vec<&str> {
    drafts.get(shown).unwrap().waits(None, true).iter().map(|item| &*item.text).collect()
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
    assert_eq!(drafts.missing_beside(), std::slice::from_ref(&key), "it is asked for, though it is not on screen");
    drafts.hear(record(&key, 1, "Look here"));
    let (puts, _) = drafts.due(0.0);
    let value = puts[0].1.value.clone();
    let input = &value.as_ref().unwrap().input;
    assert_eq!((&*input.text, &*input.queued[0].text, puts[0].1.expected_revision), ("", "Look here", 1));

    // It heard, and went away before it could say so.
    drafts.kept(shown, Err(Problem { code: code::UNAVAILABLE, ..refusal("Closed") }));
    drafts.again();
    drafts.missing(shown);
    drafts.hear(answer(&key, 2, value, true).unwrap().record);
    assert_eq!(left(&drafts, shown), ["Look here"], "once, and not twice");
}

/// What was sent came back in the box: the core had its words from before, as this window had written them down.
#[test]
fn words_that_the_core_got_as_it_went_away_do_not_come_back() {
    let away = || Problem { code: code::UNAVAILABLE, ..refusal("Closed") };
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
    drafts.kept(shown, Err(away()));
    sends(&mut drafts, shown);
    drafts.again();
    drafts.missing(shown);
    drafts.hear(record(&key, 1, "Look"));
    is_right(&mut drafts, shown);

    // They were on their way as it went, and get there once it is back.
    let (mut drafts, shown, key) = writes();
    sends(&mut drafts, shown);
    drafts.again();
    drafts.missing(shown);
    assert!(drafts.due(0.0).0.is_empty(), "one at a time");
    drafts.kept(shown, Ok(PutAnswer { accepted: true, record: record(&key, 1, "Look") }));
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
    drafts.kept(draft, answer(&key, 1, first.value.clone(), true));
    let second = sends(&mut drafts, "Second");
    assert_eq!(second.expected_revision, 1);

    let thread = ThreadId::new();
    let mut made = record(&Key { section: Section::Inputs, id: thread.to_string() }, 1, "");
    made.value.as_mut().unwrap().input.queued = first.value.unwrap().input.queued;
    drafts.hear(made);
    drafts.hear(Record { value: None, ..record(&key, 2, "") });
    drafts.kept(draft, Ok(PutAnswer { accepted: false, record: Record { value: None, ..record(&key, 2, "") } }));
    assert!(drafts.is_vacant(draft), "no other conversation begins");
    assert_eq!(left(&drafts, Shown::Thread(thread)), ["First", "Second"]);
    assert_eq!(drafts.missing_beside().len(), 1, "the core is to hear of it there");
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
    assert_eq!(drafts.missing_beside().len(), 1, "the core is to hear of it, on screen or not");
}

#[test]
fn what_waits_for_a_core_that_is_away_can_be_changed_or_dropped() {
    let (mut drafts, shown) = (Drafts::default(), Shown::Thread(ThreadId::new()));
    cut(&mut drafts, shown);
    let id = drafts.of(shown).leaving[0].id.clone();
    drafts.of(shown).due = Some(0.0);
    assert!(drafts.stays(0.0).is_none(), "nothing leaves, and it is asked once");
    drafts.of(shown).grant(Wish::Change(id));
    assert!(left(&drafts, shown).is_empty() && drafts.of(shown).text == "Look here");
    drafts.of(shown).let_go();
    assert_eq!(stands(&mut drafts, shown), ("Look here".into(), "".into()));

    let id = drafts.of(shown).queued[0].id.clone();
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
    assert_eq!(next.missing_beside(), std::slice::from_ref(&key));
    next.hear(record(&key, 1, "Look here"));
    assert_eq!(next.of(shown).text, "And there", "what was sent is in the box no more");
    let value = next.due(0.0).0.remove(0).1.value;
    assert_eq!(value.as_ref().unwrap().input.queued.len(), 1);
    next.kept(shown, answer(&key, 2, value, true));
    assert!(
        next.holds(3.0, false).is_err() && next.holds(4.0, false).unwrap().held.is_empty(),
        "the core has all of it"
    );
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
    Named { asset_id: id.into(), kind: api::messages::Kind::Image, mime_type: "image/png".into(), name: None }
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
    assert_eq!(written.text, "[Image 1] new [Image 2] a\n[Image 2] b");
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
