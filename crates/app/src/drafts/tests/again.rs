//! What waits is taken back, left as it was or deleted while others write and the core comes and goes: it is still there.

use super::{
    super::*,
    Folder, assets,
    devices::pin,
    disk::{all_of, files, given, thread, writes},
    hears, item, picture, pictured, put, record, refusal,
};
use crate::{files::File, waiting::Wish, web::points};
use serde_json::Map;

/// Another device wrote first, and that is heard before the core refuses what went from here: what went was taken for
/// what the core has, and the prompt for one that began.
#[test]
fn what_waits_again_does_so_when_another_device_was_faster() {
    let (mut drafts, shown) = (Drafts::default(), thread());
    let key = key(shown).unwrap();
    let mut waits = record(&key, 1, "");
    waits.value.as_mut().unwrap().input.queued = vec![item("Look there".into(), Vec::new())];
    drafts.hear(waits);
    let id = drafts.of(shown).queued[0].id.clone();
    drafts.of(shown).grant(Wish::Change(id));
    let there = put(&mut drafts, 2, &key);
    hears(&mut drafts, shown, Ok(PutAnswer { accepted: true, record: there }));
    drafts.of(shown).let_go();
    assert_eq!(drafts.due(f64::MAX).0.len(), 1);
    drafts.hear(record(&key, 3, "Look there, and here"));
    let written = drafts.of(shown);
    assert_eq!(written.queued.iter().map(|item| &*item.text).collect::<Vec<_>>(), ["Look there"]);
}

/// Another device had it wait again meanwhile: it was there twice, by one name.
#[test]
fn what_waits_already_does_so_once_when_it_is_left_as_it_was() {
    let (mut drafts, shown) = (Drafts::default(), thread());
    let mut waits = record(&key(shown).unwrap(), 1, "");
    waits.value.as_mut().unwrap().input.queued = vec![item("Look there".into(), Vec::new())];
    drafts.hear(waits.clone());
    let written = drafts.of(shown);
    written.grant(Wish::Change(written.queued[0].id.clone()));
    written.queued = waits.value.unwrap().input.queued;
    written.let_go();
    assert_eq!((written.queued.len(), &*written.text), (1, ""));
}

/// It had been given here, and stayed for good once the core had it: two windows could write it down in turn without end.
#[test]
fn a_file_that_was_given_here_goes_when_another_device_takes_it_out() {
    let (mut drafts, shown) = (Drafts::default(), thread());
    let key = key(shown).unwrap();
    drafts.hear(record(&key, 1, ""));
    let written = drafts.of(shown);
    written.files.push(given("a.txt"));
    let (number, bytes) = (written.files[0].number, written.files[0].bytes());
    written.settles(number, Some((picture("a"), bytes)));
    written.typed(0.0);
    let there = put(&mut drafts, 2, &key);
    drafts.hear(there);
    assert_eq!(assets(drafts.of(shown)), ["a"]);
    drafts.hear(record(&key, 3, ""));
    assert!(drafts.of(shown).files.is_empty());
}

/// What had been refused already was still taken for what the core may have, after a cut: a word of another device that it
/// had too was then one that had been erased here.
#[test]
fn a_word_of_another_device_stays_when_what_went_was_refused_before_the_cut() {
    let (mut drafts, shown) = (Drafts::default(), thread());
    let key = key(shown).unwrap();
    drafts.hear(record(&key, 1, "one"));
    drafts.of(shown).text = "one two".into();
    drafts.of(shown).typed(0.0);
    assert_eq!(drafts.due(f64::MAX).0.len(), 1);
    drafts.of(shown).text = "one".into();
    drafts.hear(record(&key, 2, "three"));
    drafts.of(shown).text = "three four".into();
    drafts.again();
    drafts.hear(record(&key, 3, "one two three five"));
    let text = &drafts.of(shown).text;
    assert!(["one", "two", "three", "four", "five"].iter().all(|word| text.contains(word)), "{text}");
}

/// The one after it started before the window heard back: the core's queue was taken as it was, and the message was gone.
#[test]
fn what_waits_again_stays_when_the_one_after_it_starts() {
    let (mut drafts, shown) = (Drafts::default(), thread());
    let key = key(shown).unwrap();
    let mut waits = record(&key, 1, "");
    waits.value.as_mut().unwrap().input.queued = ["one", "two"].map(|text| item(text.into(), Vec::new())).into();
    drafts.hear(waits);
    let id = drafts.of(shown).queued[0].id.clone();
    drafts.of(shown).grant(Wish::Change(id));
    let mut there = put(&mut drafts, 3, &key);
    assert_eq!(there.value.as_mut().unwrap().input.queued.pop().unwrap().text, "two");
    drafts.of(shown).let_go();
    hears(&mut drafts, shown, Ok(PutAnswer { accepted: true, record: there }));
    let written = drafts.of(shown);
    assert_eq!(written.queued.iter().map(|item| &*item.text).collect::<Vec<_>>(), ["one"]);
    assert!(written.is_empty());
}

/// Two others wrote before what went from here came there: it was refused, and what waited in it was taken for gone.
#[test]
fn what_waits_again_does_so_when_others_wrote_twice() {
    let (mut drafts, shown) = (Drafts::default(), thread());
    let key = key(shown).unwrap();
    let mut waits = record(&key, 1, "");
    waits.value.as_mut().unwrap().input.queued = vec![item("Look there".into(), Vec::new())];
    drafts.hear(waits);
    let id = drafts.of(shown).queued[0].id.clone();
    drafts.of(shown).grant(Wish::Change(id));
    let there = put(&mut drafts, 2, &key);
    hears(&mut drafts, shown, Ok(PutAnswer { accepted: true, record: there }));
    drafts.of(shown).let_go();
    assert_eq!(drafts.due(f64::MAX).0.len(), 1);
    drafts.hear(record(&key, 4, "Look there, and here"));
    let written = drafts.of(shown);
    assert_eq!(written.queued.iter().map(|item| &*item.text).collect::<Vec<_>>(), ["Look there"]);
}

/// The box has again what the core last said, but something else went from here since, with other files or none: that
/// nobody touched it was wrong, and what another device made of what went took its place.
#[test]
fn what_is_in_the_box_again_stays_when_another_device_goes_on_with_what_went() {
    for with_picture in [false, true] {
        let (mut drafts, shown) = (Drafts::default(), thread());
        let key = key(shown).unwrap();
        drafts.hear(record(&key, 1, "one"));
        let written = drafts.of(shown);
        written.text = "two".into();
        written.files.extend(with_picture.then(|| File::known(picture("a"))));
        written.typed(0.0);
        assert_eq!(drafts.due(f64::MAX).0.len(), 1);
        drafts.again();
        let written = drafts.of(shown);
        (written.text, written.files) = ("one".into(), Vec::new());
        drafts.hear(pictured(&key, 3, "two\nthree", &["a", "b"]));
        let text = &drafts.of(shown).text;
        assert!(text.contains("one") && text.contains("three"), "{with_picture}: {text}");
    }
}

/// The arrow asked for one that was on its way, which cannot be taken back, and the one before it was out of reach.
#[test]
fn the_last_one_to_take_back_is_not_on_its_way() {
    let (mut drafts, shown) = (Drafts::default(), thread());
    let key = key(shown).unwrap();
    let mut waits = record(&key, 1, "");
    waits.value.as_mut().unwrap().input.queued = vec![item("one".into(), Vec::new())];
    drafts.hear(waits);
    drafts.of(shown).send(item("two".into(), Vec::new()), false);
    assert_eq!(drafts.of(shown).last().unwrap().text, "two");
    assert_eq!(drafts.due(f64::MAX).0.len(), 1);
    let written = drafts.of(shown);
    assert_eq!(written.last().unwrap().text, "one");
    let id = written.last().unwrap().id.clone();
    written.grant(Wish::Change(id));
    assert_eq!(written.text, "one");
}

/// It was taken back into the box, which went to the core, and then waited again: the core said so of a text that another
/// device had gone on with, and the message was in neither.
#[test]
fn what_waits_again_does_so_when_another_goes_on_with_it_as_a_draft() {
    let (mut drafts, shown) = (Drafts::default(), thread());
    let key = key(shown).unwrap();
    let mut waits = record(&key, 1, "");
    waits.value.as_mut().unwrap().input.queued = vec![item("one".into(), Vec::new())];
    drafts.hear(waits);
    let id = drafts.of(shown).queued[0].id.clone();
    drafts.of(shown).grant(Wish::Change(id));
    assert_eq!(drafts.due(f64::MAX).0.len(), 1);
    drafts.of(shown).let_go();
    drafts.again();
    drafts.of(shown).text = "two".into();
    drafts.hear(record(&key, 3, "one\nthree"));
    let written = drafts.of(shown);
    assert_eq!(written.queued.iter().map(|item| &*item.text).collect::<Vec<_>>(), ["one"]);
    assert!(written.text.contains("two") && written.text.contains("three"), "{}", written.text);
}

/// The answer to what went first was lost, and the same went again: that was refused, with what the first one said. The
/// message that waits again was taken for one that the second had, and was gone.
#[test]
fn what_waits_again_does_so_when_what_went_had_to_go_twice() {
    let (mut drafts, shown) = (Drafts::default(), thread());
    let key = key(shown).unwrap();
    let mut waits = record(&key, 1, "");
    waits.value.as_mut().unwrap().input.queued = vec![item("one".into(), Vec::new())];
    drafts.hear(waits);
    let id = drafts.of(shown).queued[0].id.clone();
    drafts.of(shown).grant(Wish::Change(id));
    let there = put(&mut drafts, 2, &key);
    drafts.again();
    let (letter, _) = drafts.due(f64::MAX).0.remove(0);
    drafts.of(shown).let_go();
    drafts.kept(letter, Ok(PutAnswer { accepted: false, record: there }));
    let written = drafts.of(shown);
    assert_eq!(written.queued.iter().map(|item| &*item.text).collect::<Vec<_>>(), ["one"]);
    assert!(written.is_empty());
}

/// The one before it started as the message that waits again was on its way: the answer to that says no. The box was as
/// empty as what went, which was taken for what came back, and the message was gone.
#[test]
fn what_waits_again_stays_when_the_one_before_it_starts() {
    let (mut drafts, shown) = (Drafts::default(), thread());
    let key = key(shown).unwrap();
    let mut waits = record(&key, 1, "");
    waits.value.as_mut().unwrap().input.queued = ["one", "two"].map(|text| item(text.into(), Vec::new())).into();
    drafts.hear(waits);
    let id = drafts.of(shown).queued[1].id.clone();
    drafts.of(shown).grant(Wish::Change(id));
    drafts.of(shown).text.clear();
    drafts.of(shown).typed(0.0);
    let there = put(&mut drafts, 2, &key);
    hears(&mut drafts, shown, Ok(PutAnswer { accepted: true, record: there }));
    drafts.of(shown).let_go();
    let (letter, _) = drafts.due(f64::MAX).0.remove(0);
    drafts.hear(record(&key, 3, ""));
    drafts.kept(letter, Ok(PutAnswer { accepted: false, record: record(&key, 3, "") }));
    assert_eq!(drafts.of(shown).queued.iter().map(|item| &*item.text).collect::<Vec<_>>(), ["two"]);
}

/// It started here as another device had it back in a box: the core takes what goes from here, but not the message that it
/// sent already. That went again and again.
#[test]
fn what_started_does_not_wait_once_the_core_said_so() {
    let (mut drafts, shown) = (Drafts::default(), thread());
    let key = key(shown).unwrap();
    let mut waits = record(&key, 1, "");
    waits.value.as_mut().unwrap().input.queued = vec![item("one".into(), Vec::new())];
    drafts.hear(waits);
    let id = drafts.of(shown).queued[0].id.clone();
    drafts.of(shown).grant(Wish::Change(id));
    let there = put(&mut drafts, 2, &key);
    hears(&mut drafts, shown, Ok(PutAnswer { accepted: true, record: there }));
    drafts.of(shown).let_go();
    let mut there = put(&mut drafts, 3, &key);
    assert_eq!(there.value.as_mut().unwrap().input.queued.pop().unwrap().text, "one");
    drafts.hear(there.clone());
    hears(&mut drafts, shown, Ok(PutAnswer { accepted: true, record: there }));
    assert!(drafts.of(shown).queued.is_empty());
    assert!(drafts.due(f64::MAX).0.is_empty(), "it went again");
}

/// The box went twice because of a cut, and the one before it started in between.
#[test]
fn what_waits_again_stays_when_the_one_before_it_starts_after_a_cut() {
    let (mut drafts, shown) = (Drafts::default(), thread());
    let key = key(shown).unwrap();
    let mut waits = record(&key, 1, "");
    waits.value.as_mut().unwrap().input.queued = ["one", "two"].map(|text| item(text.into(), Vec::new())).into();
    drafts.hear(waits);
    let id = drafts.of(shown).queued[1].id.clone();
    drafts.of(shown).grant(Wish::Change(id));
    let mut there = put(&mut drafts, 3, &key);
    there.value.as_mut().unwrap().input.queued.clear();
    drafts.again();
    let (letter, _) = drafts.due(f64::MAX).0.remove(0);
    drafts.of(shown).let_go();
    drafts.kept(letter, Ok(PutAnswer { accepted: false, record: there }));
    assert_eq!(drafts.of(shown).queued.iter().map(|item| &*item.text).collect::<Vec<_>>(), ["two"]);
}

/// The core takes what is written every second, and the file is still on its way: the disk never had it.
#[test]
fn a_file_that_is_long_on_its_way_is_there_in_the_next_window_as_the_person_writes() {
    let (folder, shown) = (Folder::new(), thread());
    let mut drafts = folder.next();
    let key = drafts.missing(shown).unwrap();
    let mut file = File::coming("a.txt".into(), false);
    file.comes(all_of("a.txt"), false);
    assert!(file.gives().is_some());
    drafts.of(shown).files.push(file);
    for second in 0..8 {
        let now = f64::from(second);
        drafts.of(shown).text.push('a');
        drafts.of(shown).typed(now);
        let mut puts = drafts.due(now + 0.9).0;
        let (letter, asked) = puts.remove(0);
        let there = Record { value: asked.value, ..record(&key, u64::from(second as u32) + 1, "") };
        drafts.kept(letter, Ok(PutAnswer { accepted: true, record: there }));
        folder.holds(&mut drafts, now + 0.9, false);
    }
    let mut next = folder.next();
    assert_eq!(files(next.of(shown)), [(Some("a.txt".into()), None)]);
}

/// A core that was too busy took nothing. That was taken for the one that may have reached it, instead of the next.
#[test]
fn what_waits_again_does_so_when_the_core_was_too_busy_before() {
    let (mut drafts, shown) = (Drafts::default(), thread());
    let key = key(shown).unwrap();
    let mut waits = record(&key, 1, "");
    waits.value.as_mut().unwrap().input.queued = vec![item("one".into(), Vec::new())];
    drafts.hear(waits);
    drafts.of(shown).text = "a".into();
    drafts.of(shown).typed(0.0);
    let (letter, _) = drafts.due(f64::MAX).0.remove(0);
    drafts.kept(letter, Err(Problem { code: code::UNAVAILABLE, ..refusal("busy") }));
    drafts.of(shown).text.clear();
    let id = drafts.of(shown).queued[0].id.clone();
    drafts.of(shown).grant(Wish::Change(id));
    drafts.of(shown).text.clear();
    drafts.of(shown).typed(1.0);
    let (letter, asked) = drafts.due(f64::MAX).0.remove(0);
    assert!(asked.value.is_none(), "it takes the one that waits away");
    drafts.kept(letter, Err(link::away()));
    drafts.of(shown).let_go();
    drafts.again();
    drafts.hear(Record { value: None, ..record(&key, 2, "") });
    assert_eq!(drafts.of(shown).queued.iter().map(|item| &*item.text).collect::<Vec<_>>(), ["one"]);
}

/// The core heard that it was taken out, and is told which messages it may take for deleted elsewhere: not this one, also
/// in the next window.
#[test]
fn what_was_taken_back_on_its_way_and_waits_again_is_not_taken_for_deleted() {
    let (folder, shown) = (Folder::new(), thread());
    let mut drafts = folder.next();
    let key = drafts.missing(shown).unwrap();
    drafts.hear(record(&key, 1, ""));
    drafts.of(shown).send(item("Look".into(), Vec::new()), false);
    let (letter, asked) = drafts.due(0.0).0.remove(0);
    assert_eq!(asked.unheard.len(), 1);
    // It has it, and the line is cut before it could say so.
    drafts.kept(letter, Err(link::away()));
    let id = asked.unheard[0].clone();
    drafts.of(shown).grant(Wish::Change(id));
    drafts.again();
    let (letter, _) = drafts.due(1.0).0.remove(0);
    drafts
        .kept(letter, Ok(PutAnswer { accepted: false, record: Record { value: asked.value, ..record(&key, 2, "") } }));
    let there = put(&mut drafts, 3, &key);
    hears(&mut drafts, shown, Ok(PutAnswer { accepted: true, record: there }));
    drafts.of(shown).let_go();
    folder.leaves(&mut drafts);
    let mut next = folder.next();
    for drafts in [&mut drafts, &mut next] {
        let asked = drafts.due(f64::MAX).0.remove(0).1;
        assert_eq!((asked.value.unwrap().input.queued.len(), asked.unheard.len()), (1, 0));
    }
}

/// The core has what was sent, and the line is cut before its answer. Another device takes it back to change it: its
/// words left the box here, and went from both.
#[test]
fn what_another_device_took_back_is_not_lost_with_what_was_sent_here() {
    let (mut drafts, shown) = (Drafts::default(), thread());
    let key = drafts.missing(shown).unwrap();
    drafts.hear(record(&key, 1, "Look"));
    let sent = drafts.of(shown).leave();
    drafts.of(shown).send(sent, false);
    let (letter, _) = drafts.due(0.0).0.remove(0);
    drafts.kept(letter, Err(link::away()));
    drafts.again();
    let (letter, _) = drafts.due(1.0).0.remove(0);
    drafts.kept(letter, Ok(PutAnswer { accepted: false, record: record(&key, 3, "Look") }));
    let asked = drafts.due(2.0).0.remove(0).1;
    let there = asked.value.is_some_and(|value| value.input.text == "Look" || !value.input.queued.is_empty());
    assert!(there && asked.unheard.is_empty());
}

/// The same for one that the disk had too, and that was read once it was taken back.
#[test]
fn what_was_read_since_it_was_taken_back_is_not_taken_for_deleted() {
    let (mut drafts, shown) = (Drafts::default(), thread());
    drafts.hear(record(&key(shown).unwrap(), 1, ""));
    let written = drafts.of(shown);
    let sent = item("Look".into(), Vec::new());
    written.send(sent.clone(), false);
    written.grant(Wish::Change(sent.id.clone()));
    written.leaving.push(sent);
    written.let_go();
    assert_eq!((written.leaving.len(), written.unheard_of().len()), (1, 0));
}

/// It was in the box there as well as in the message that another tab took back, and only the message had it here.
#[test]
fn a_pin_comes_back_with_the_message_that_another_one_takes_back() {
    let (mut drafts, shown) = (Drafts::default(), thread());
    let key = key(shown).unwrap();
    let more: Map<_, _> = [(points::FIELD.into(), points::values(&pin(8)).into())].into_iter().collect();
    let mut both = record(&key, 1, "Then");
    let input = &mut both.value.as_mut().unwrap().input;
    input.queued = vec![Queued { more: more.clone(), ..item("Look".into(), Vec::new()) }];
    input.more.clone_from(&more);
    drafts.hear(both);
    let written = drafts.of(shown);
    written.points.clear();
    written.text = "Then this".into();
    let mut back = record(&key, 2, "Look\nThen");
    back.value.as_mut().unwrap().input.more = more;
    drafts.hear(back);
    let written = drafts.of(shown);
    let pins: Vec<_> = written.points.all().iter().map(|pin| &*pin.id).collect();
    assert_eq!((written.queued.len(), pins), (0, vec!["8"]));
}

/// The core was given it again, which the next window forgot once another tab had it too: it went when what was written
/// before it came back.
#[test]
fn a_file_that_the_core_was_given_again_stays_with_two_tabs_on_the_disk() {
    let (folder, shown) = (Folder::new(), thread());
    let mut known = record(&key(shown).unwrap(), 1, "Look");
    known.value.as_mut().unwrap().input.attachments = vec![picture("a")];
    let (mut one, mut other) = (folder.next(), folder.next());
    for (drafts, text) in [(&mut other, "Look there"), (&mut one, "Look here")] {
        drafts.hear(known.clone());
        drafts.of(shown).text = text.into();
        drafts.of(shown).typed(0.0);
    }
    one.of(shown).files[0].is_given = true;
    folder.leaves(&mut other);
    folder.leaves(&mut one);
    let mut next = folder.next();
    next.hear(record(&key(shown).unwrap(), 2, "Look"));
    assert_eq!(assets(next.of(shown)), ["a"]);
}

/// A tab made the file of the box lighter and gave that one to the core, then read a message that another tab had sent
/// with the file as it was. Taken back, that one was held for taken out there, and the lighter one for taken out here.
#[test]
fn a_file_that_is_back_with_a_message_stays_when_the_core_has_a_lighter_one() {
    let (mut drafts, shown) = (Drafts::default(), thread());
    let key = key(shown).unwrap();
    drafts.hear(pictured(&key, 1, "one", &["a"]));
    let written = drafts.of(shown);
    written.files = vec![File::known(picture("lighter"))];
    written.typed(0.0);
    assert_eq!(drafts.due(f64::MAX).0.len(), 1);
    let written = drafts.of(shown);
    written.files.clear();
    written.leaving.push(item("two".into(), vec![picture("a")]));
    let id = written.leaving[0].id.clone();
    written.grant(Wish::Change(id));
    drafts.hear(pictured(&key, 3, "one\nthree", &["lighter"]));
    assert_eq!(assets(drafts.of(shown)), ["a"]);
}

/// The same for a pin: another tab still had the box without it, and gave that to the core.
#[test]
fn a_pin_that_is_back_with_a_message_stays_when_the_core_has_the_box_without_it() {
    let (folder, shown) = (Folder::new(), thread());
    let key = key(shown).unwrap();
    let mut known = record(&key, 1, "Look");
    known.value.as_mut().unwrap().input.more.insert(points::FIELD.into(), points::values(&pin(8)).into());
    for closes in [false, true] {
        let mut drafts = folder.next();
        drafts.hear(known.clone());
        let written = drafts.of(shown);
        let sent = written.leave();
        written.leaving.push(sent.clone());
        written.grant(Wish::Change(sent.id));
        writes(&mut drafts, shown, "Look here", 0.0);
        if closes {
            folder.leaves(&mut drafts);
            drafts = folder.next();
        }
        drafts.hear(record(&key, 2, "Look"));
        assert_eq!(drafts.of(shown).points.all().len(), 1, "closes: {closes}");
        // Taken out by hand, it does not come back.
        drafts.hear(Record { revision: 3, ..known.clone() });
        drafts.of(shown).points.clear();
        drafts.hear(Record { revision: 4, ..known.clone() });
        assert_eq!(drafts.of(shown).points.all().len(), 0, "closes: {closes}");
    }
}
