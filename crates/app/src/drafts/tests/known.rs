//! What the core had is there in a window that opens without it, until that core says what it has.

use super::{
    super::*,
    Folder,
    disk::{thread, wait, writes},
    item, record, refusal,
};
use api::{ThreadId, Time, composer::Named, messages::Kind};
use serde_json::json;
use std::{fs, sync::atomic::Ordering::Relaxed};

/// A window whose disk is still being read, though the core is there.
fn slow() -> Drafts {
    let mut drafts = Drafts::default();
    drafts.known_here.last.reads.store(true, Relaxed);
    drafts.again();
    drafts
}

/// The core had all of it, and was away when the window opened: the box was empty until it was back.
#[test]
fn what_the_core_has_shows_in_a_window_that_opens_without_it() {
    let (folder, shown) = (Folder::new(), Shown::Thread(ThreadId::new()));
    let private = Shown::Thread(ThreadId::new());
    let mut drafts = folder.next();
    drafts.again();
    let key = drafts.missing(shown).unwrap();
    drafts.hear(record(&key, 3, "Half a sentence"));
    let secret = drafts.missing(private).unwrap();
    drafts.hear(Record { private_mode: Some(true), ..record(&secret, 1, "Between us") });
    assert!(drafts.knows(0.0).is_err(), "the core has yet to say the rest");
    assert!(drafts.is_whole().is_empty(), "it said what it has of both");
    assert!(drafts.knows(0.0).is_err());
    let known = drafts.knows(2.0).unwrap();
    assert!(drafts.knows(9.0).is_err(), "nothing changed");
    assert_eq!(
        known.all.iter().map(|record| &record.key.id).collect::<Vec<_>>(),
        [&key.id],
        "what is private is not kept"
    );

    let file = folder.0.join(KNOWN);
    wait(known.write(&file)).unwrap();
    let mut next = folder.next();
    let _reads = next.left();
    next.again();
    next.is_whole();
    assert!(next.knows(f64::MAX).is_err(), "it is not written over before it was read");
    assert!(next.recalls());
    next.knows_no_more();
    assert!(!next.recalls(), "that machine let go of this device meanwhile");
    let mut next = folder.next();
    next.knew(wait(read_known(&file)));
    assert_eq!(next.of(shown).text, "Half a sentence");
    assert!(matches!(next.holds(9.0, true), Err(None)), "the core has it");
    next.of(shown).text.push_str(", and the rest");
    next.of(shown).typed(1.0);
    next.stays(2.0);
    next.again();
    let (puts, _) = next.due(3.0);
    assert_eq!((puts[0].1.expected_revision, puts.len()), (3, 1));
    // Nothing is left there once the box is empty.
    drafts.hear(record(&key, 4, "A sentence"));
    let late = drafts.knows(f64::MAX).unwrap();
    drafts.hear(record(&key, 5, ""));
    wait(drafts.knows(f64::MAX).unwrap().write(&file)).unwrap();
    assert!(!file.exists());
    wait(late.write(&file)).unwrap();
    drafts.hear(record(&key, 6, "Another"));
    let last = drafts.knows(f64::MAX).unwrap();
    let gone = drafts.knows_no_more();
    wait(last.write(&file)).unwrap();
    assert!(!file.exists(), "one came after the last, and one after the machine let go of this device");
    fs::write(&file, "[]").unwrap();
    wait(gone.write(&file)).unwrap();
    assert!(!file.exists(), "one was being written as it let go");
}

/// The window went while the disk had yet to take what was given to it a moment before.
#[test]
fn what_the_core_has_is_written_again_when_the_window_goes_before_the_disk_has_it() {
    let (folder, shown) = (Folder::new(), thread());
    let mut drafts = folder.next();
    drafts.hear(record(&key(shown).unwrap(), 1, "Look"));
    drafts.is_whole();
    let first = drafts.knows(f64::MAX).unwrap();
    drafts.writes_again();
    let last = drafts.knows(f64::MAX).unwrap();
    wait(first.write(&folder.0.join(KNOWN))).unwrap();
    wait(last.write(&folder.0.join(KNOWN))).unwrap();
    drafts.writes_again();
    assert!(drafts.knows(f64::MAX).is_err(), "the disk has it");
}

/// The box of a project has one name for ever: the core let go of it, and somebody wrote there again.
#[test]
fn a_box_that_begins_again_takes_the_place_of_the_one_before() {
    let shown = Shown::draft_of(Some(ProjectId::new()));
    let anew = |text: &str| {
        let mut drafts = Drafts::default();
        let key = drafts.missing(shown).unwrap();
        drafts.knew(vec![record(&key, 5, "Sent since")]);
        if !text.is_empty() {
            writes(&mut drafts, shown, text, 0.0);
        }
        drafts.hear(Record { updated_at: Time(1 << 40), ..record(&key, 1, "Another") });
        drafts.of(shown).text.clone()
    };
    assert_eq!(anew(""), "Another");
    let both = anew("Mine");
    assert!(both.contains("Another") && both.contains("Mine"), "{both}");
}

/// The core lost what it had, too soon to have let go of it: this window has the last copy.
#[test]
fn a_draft_that_the_core_lost_is_given_back() {
    let shown = Shown::draft_of(Some(ProjectId::new()));
    let mut drafts = Drafts::default();
    let key = drafts.missing(shown).unwrap();
    drafts.hear(Record { updated_at: Time::now(), ..record(&key, 5, "Half a sentence") });
    drafts.hear(Record { value: None, ..record(&key, 0, "") });
    let written = drafts.of(shown);
    assert_eq!((&*written.text, written.due), ("Half a sentence", Some(0.0)));
}

/// It was sent from another device while this one was off, or its conversation was erased, and the core let go of it.
#[test]
fn a_draft_that_is_gone_does_not_come_back_from_a_window_that_was_away() {
    let folder = Folder::new();
    let (gone, written) = [(), ()].map(|()| Shown::again(None, Some(MessageId::new().to_string()))).into();
    let erased = thread();
    let mut drafts = folder.next();
    let known = [gone, erased, written].map(|shown| record(&drafts.missing(shown).unwrap(), 2, "Sent since"));
    let mut next = folder.next();
    let all = [gone, erased, written].map(|shown| next.of(shown).text.clone());
    assert_eq!(all, [""; 3]);
    next.knew(known.to_vec());
    next.of(written).text.push_str(" and more");
    next.of(written).typed(0.0);
    next.again();
    let asked = next.is_whole();
    let asked: HashSet<_> = asked.iter().map(|key| &key.id).collect();
    assert_eq!(asked, known[..2].iter().map(|record| &record.key.id).collect(), "the other goes by itself");
    for record in &known {
        next.hear(Record { revision: 0, value: None, ..record.clone() });
    }
    assert!(next.of(gone).is_empty() && next.of(gone).due.is_none());
    // Only the core knows that the conversation is no more: it is given the box, and says so.
    let sent = next.due(9.0).0.into_iter().find(|(letter, _)| letter.0 == erased).unwrap();
    let refused = Problem { data: Some(json!({ "reason": "thread-deleted" })), ..refusal("deleted") };
    assert_eq!(next.kept(sent.0, Err(refused)), None, "nobody wrote there since");
    assert!(next.of(erased).is_empty() && next.of(erased).due.is_none());
    assert_eq!(next.of(written).text, "Sent since and more", "what was written here since is given again");
    assert!(next.entries().len() == 1);
}

/// The disk is slower than the core, which lost a draft and does not name it: the core is asked before it is over.
#[test]
fn what_a_slow_disk_had_is_asked_for_after_the_core_said_what_it_has() {
    let [lost, named] = [(), ()].map(|()| Shown::draft_of(Some(ProjectId::new())));
    let mut drafts = slow();
    let [lost_key, named_key] = [lost, named].map(|shown| key(shown).unwrap());
    drafts.hear(record(&named_key, 3, "Newer"));
    assert!(drafts.is_whole().is_empty());
    let had = Record { updated_at: Time::now(), ..record(&lost_key, 5, "Half a sentence") };
    let asks = drafts.knew(vec![had.clone(), record(&named_key, 2, "Older")]);
    assert_eq!(asks.iter().map(|key| &key.id).collect::<Vec<_>>(), [&lost_key.id]);
    assert_eq!([lost, named].map(|shown| drafts.of(shown).text.clone()), ["Half a sentence", "Newer"]);
    drafts.hear(Record { revision: 0, value: None, ..had });
    let written = drafts.of(lost);
    assert_eq!((&*written.text, written.due), ("Half a sentence", Some(0.0)));
    // What it only read goes with the machine that lets go of this device.
    let mut drafts = Drafts::default();
    drafts.knew(vec![record(&named_key, 2, "Older")]);
    drafts.knows_no_more();
    assert!(drafts.of(named).is_empty());
}

/// The same with a disk that is read once the core said that it has less: this phone has the last copy.
#[test]
fn what_a_slow_disk_had_is_given_back_to_a_core_that_lost_it() {
    let [lost, before, over] = [(), (), ()].map(|()| Shown::draft_of(Some(ProjectId::new())));
    let mut drafts = slow();
    let [lost_key, before_key, over_key] = [lost, before, over].map(|shown| drafts.missing(shown).unwrap());
    let now = Time::now();
    drafts.hear(Record { value: None, ..record(&lost_key, 0, "") });
    drafts.hear(Record { updated_at: Time(now.0 - 9), ..record(&before_key, 3, "Half") });
    drafts.hear(Record { value: None, ..record(&over_key, 0, "") });
    drafts.is_whole();
    let had = |key, updated_at| Record { updated_at, ..record(key, 5, "Half a sentence") };
    let asks = drafts.knew(vec![had(&lost_key, now), had(&before_key, now), had(&over_key, Time(1))]);
    assert!(asks.is_empty(), "it said what it has of each");
    for shown in [lost, before] {
        let written = drafts.of(shown);
        assert_eq!((&*written.text, written.due), ("Half a sentence", Some(0.0)));
    }
    assert!(drafts.of(over).is_empty(), "it was sent or deleted long ago");
}

/// Somebody wrote there before the disk was read: that goes to the core after what both have of it.
#[test]
fn what_a_core_lost_joins_what_was_written_before_the_disk_was_read() {
    let text = |at| {
        let (shown, mut drafts) = (Shown::draft_of(Some(ProjectId::new())), slow());
        let key = drafts.missing(shown).unwrap();
        drafts.hear(Record { value: None, ..record(&key, 0, "") });
        drafts.is_whole();
        writes(&mut drafts, shown, "Mine", 0.0);
        assert!(drafts.due(9.0).0.is_empty(), "it waits for the disk");
        drafts.knew(vec![Record { updated_at: at, ..record(&key, 5, "Half a sentence") }]);
        assert_eq!(drafts.due(9.0).0.len(), 1);
        drafts.of(shown).text.clone()
    };
    let both = text(Time::now());
    assert!(both.contains("Half a sentence") && both.contains("Mine"), "{both}");
    assert_eq!(text(Time(1)), "Mine", "that one was sent long ago");
}

/// The core lost what the disk has, and all that it has itself stays: what waits, and a file.
#[test]
fn a_slow_disk_takes_nothing_from_what_the_core_has() {
    let (shown, mut drafts) = (thread(), slow());
    let key = drafts.missing(shown).unwrap();
    let mut said = record(&key, 3, "");
    let input = &mut said.value.as_mut().unwrap().input;
    input.queued = vec![item("Do it".into(), Vec::new())];
    input.attachments =
        vec![Named { asset_id: "notes".into(), kind: Kind::File, mime_type: "text/plain".into(), name: None }];
    drafts.hear(said);
    assert!(drafts.of(shown).files.is_empty(), "the disk comes first");
    writes(&mut drafts, shown, "Mine", 0.0);
    drafts.knew(vec![record(&key, 5, "Half a sentence")]);
    let sent = drafts.due(9.0).0.remove(0).1.value.unwrap().input;
    assert_eq!((sent.queued.len(), sent.attachments.len()), (1, 1));
    assert!(sent.text.contains("Half a sentence") && sent.text.contains("Mine"), "{}", sent.text);
}

/// A disk that never answers, or does once the window went on without it.
#[test]
fn a_disk_that_takes_too_long_holds_nothing_for_ever() {
    let (shown, mut drafts) = (thread(), slow());
    let key = drafts.missing(shown).unwrap();
    drafts.hear(record(&key, 3, "Half"));
    writes(&mut drafts, shown, "Mine", 0.0);
    let (puts, next) = drafts.due(1.0);
    assert!(puts.is_empty() && next.is_some(), "the window looks again by itself");
    let (puts, _) = drafts.due(1.0 + next.unwrap());
    let text = &puts[0].1.value.as_ref().unwrap().input.text;
    assert!(text.contains("Half") && text.contains("Mine"), "{text}");
    let had = drafts.of(shown).text.clone();
    drafts.knew(vec![record(&key, 2, "Older")]);
    assert_eq!(drafts.of(shown).text, had);
}

/// It went as the window was put away, and the person erased it as the window came back, all before the disk was read.
#[test]
fn what_the_core_took_is_later_than_what_it_said_before() {
    let (shown, mut drafts) = (thread(), slow());
    let key = drafts.missing(shown).unwrap();
    let none = Record { value: None, ..record(&key, 0, "") };
    drafts.hear(none);
    writes(&mut drafts, shown, "Mine", 0.0);
    let went = drafts.due(f64::MAX).0.remove(0).0;
    drafts.kept(went, Ok(PutAnswer { accepted: true, record: record(&key, 1, "Mine") }));
    writes(&mut drafts, shown, "", 1.0);
    drafts.knew(Vec::new());
    let put = drafts.due(9.0).0.remove(0).1;
    assert_eq!(
        (put.expected_revision, put.value.map(|value| value.input.text).unwrap_or_default()),
        (1, String::new())
    );
    // One that is erased for good meanwhile does not come back with what was said before.
    let mut drafts = slow();
    drafts.hear(record(&key, 3, "Half"));
    drafts.erased(shown);
    drafts.knew(Vec::new());
    assert!(drafts.of(shown).is_empty());
}

/// The core counted up to the same number since, or went away once more before the disk was read.
#[test]
fn what_a_core_lost_is_known_by_its_date_and_on_a_later_connection() {
    let text = |(revision, value): (u64, &str), is_cut: bool| {
        let (shown, mut drafts) = (Shown::draft_of(Some(ProjectId::new())), slow());
        let key = drafts.missing(shown).unwrap();
        let now = Time::now();
        let said = Record { updated_at: now, ..record(&key, revision, value) };
        drafts.hear(said.clone());
        if is_cut {
            drafts.again();
        }
        drafts.knew(vec![Record { updated_at: Time(now.0 - 9), ..record(&key, 5, "Half a sentence") }]);
        drafts.hear(said);
        drafts.of(shown).text.clone()
    };
    let both = text((5, "Another"), false);
    assert!(both.contains("Half a sentence") && both.contains("Another"), "{both}");
    assert_eq!(text((0, ""), true), "Half a sentence");
    assert_eq!(text((6, "Another"), false), "Another", "the core has a later one");
}

/// A core that lost what came last still has it wait, and it is in the box again, where the person changes it.
#[test]
fn what_was_taken_back_does_not_wait_again_in_a_core_that_lost_that() {
    let (shown, mut drafts) = (thread(), Drafts::default());
    drafts.again();
    let key = drafts.missing(shown).unwrap();
    let has = |revision| {
        let mut record = record(&key, revision, "");
        record.value.as_mut().unwrap().input.queued = vec![item("Do it".into(), Vec::new())];
        record.value.as_mut().unwrap().input.queued[0].id = "one".into();
        record
    };
    drafts.hear(has(5));
    drafts.of(shown).cancel();
    drafts.again();
    drafts.hear(has(3));
    let written = drafts.of(shown);
    assert!(written.queued.is_empty() && written.leaving.is_empty(), "it would be sent");
    assert_eq!(written.text, "Do it");
}

/// Another device had it begin elsewhere since, which the core said before the disk was read.
#[test]
fn a_slow_disk_leaves_a_draft_where_the_core_has_it() {
    let (first, then) = (ProjectId::new(), ProjectId::new());
    let at = |project: ProjectId, revision| {
        let mut record = record(&Key { section: Section::Drafts, id: MessageId::new().to_string() }, revision, "Look");
        let draft = json!({ "projectId": project, "worktree": false });
        record.value.as_mut().unwrap().draft = Some(serde_json::from_value(draft).unwrap());
        record
    };
    let known = at(first, 5);
    let mut drafts = slow();
    drafts.hear(Record { key: known.key.clone(), ..at(then, 7) });
    drafts.knew(vec![known]);
    let shown: Vec<_> = drafts.boxes.keys().filter_map(|shown| shown.draft()?).collect();
    assert_eq!(shown, [then]);
    // The disk took too long.
    let known = at(first, 5);
    let mut drafts = slow();
    drafts.hear(Record { key: known.key.clone(), ..at(then, 7) });
    drafts.due(0.0);
    drafts.due(9.0);
    drafts.knew(vec![known]);
    assert!(drafts.boxes.keys().all(|shown| shown.draft() == Some(Some(then))));
}

/// It was to be given to the core as that came back.
#[test]
fn a_box_that_was_emptied_before_the_disk_was_read_is_asked_for() {
    let (shown, mut drafts) = (thread(), Drafts::default());
    let key = drafts.missing(shown).unwrap();
    let writes = |drafts: &mut Drafts, text: &str| {
        let written = drafts.of(shown);
        written.text = text.into();
        written.typed(0.0);
    };
    writes(&mut drafts, "One");
    drafts.known_here.last.reads.store(true, Relaxed);
    drafts.again();
    writes(&mut drafts, "");
    // The core says all that it has before the disk answers, or after that.
    for is_first in [true, false] {
        drafts.known_here.last.reads.store(true, Relaxed);
        drafts.of(shown).asked = true;
        drafts.known_here.is_whole = false;
        assert!(!is_first || drafts.is_whole().is_empty(), "the disk is still being read");
        let asked = drafts.knew(vec![record(&key, 5, "Two")]);
        let asked = if is_first { asked } else { drafts.is_whole() };
        assert_eq!(asked.iter().map(|key| &key.id).collect::<Vec<_>>(), [&key.id]);
    }
}

#[test]
fn a_box_that_the_core_has_nothing_of_is_asked_for_once() {
    let (shown, mut drafts) = (thread(), Drafts::default());
    drafts.again();
    assert!(drafts.missing(shown).is_some());
    drafts.is_whole();
    assert!(drafts.missing(shown).is_none(), "it is asked for already");
}

/// The window goes and comes back while the disk is being read, and another device writes there as the core answers.
#[test]
fn what_another_device_wrote_after_an_answer_is_not_lost_with_what_was_before() {
    let (shown, mut drafts) = (thread(), slow());
    let key = drafts.missing(shown).unwrap();
    drafts.of(shown).text = "One".into();
    drafts.of(shown).typed(0.0);
    let (letter, _) = drafts.due(f64::MAX).0.remove(0);
    let at = |revision, text| Record { updated_at: Time(revision as i64), ..record(&key, revision, text) };
    drafts.hear(at(2, "Two"));
    drafts.kept(letter, Ok(PutAnswer { accepted: true, record: at(1, "One") }));
    drafts.knew(Vec::new());
    assert_eq!(drafts.of(shown).text, "Two");
}

/// The core came back from a copy of a moment before: it counts up from there, and the box here has what was lost.
#[test]
fn what_a_core_lost_of_a_box_stays_with_what_was_written_there_since() {
    let shown = thread();
    let after = |revision, text, at| {
        let mut drafts = Drafts::default();
        drafts.again();
        let key = drafts.missing(shown).unwrap();
        let now = Time::now().0;
        drafts.hear(Record { updated_at: Time(now), ..record(&key, 5, "One two") });
        drafts.again();
        drafts.hear(Record { updated_at: Time(now + at), ..record(&key, revision, text) });
        let written = drafts.of(shown);
        assert!(written.due.is_some(), "the core is given it");
        written.text.clone()
    };
    let both = after(4, "One three", 9);
    assert!(both.contains("two") && both.contains("three"), "{both}");
    assert!(after(3, "One", -9).contains("two"));
}

/// The box goes to a core that has nothing of it as the person sends what is in it, and the conversation is no more.
#[test]
fn a_prompt_for_a_conversation_that_was_erased_meanwhile_comes_back() {
    let shown = thread();
    let mut drafts = Drafts::default();
    let key = drafts.missing(shown).unwrap();
    drafts.hear(record(&key, 5, "Look"));
    drafts.again();
    drafts.hear(Record { revision: 0, value: None, ..record(&key, 0, "") });
    let sent = drafts.due(9.0).0.remove(0);
    drafts.of(shown).send(item("Do it".into(), Vec::new()), false);
    let refused = Problem { data: Some(json!({ "reason": "thread-deleted" })), ..refusal("deleted") };
    assert!(drafts.kept(sent.0, Err(refused)).is_some(), "the person is told");
    assert!(drafts.of(shown).text.contains("Do it"), "{}", drafts.of(shown).text);
}
