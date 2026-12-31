//! A window that goes with a file that the core has yet to take: the next one has all that the person had, once.

use super::{
    super::{held::Left, *},
    Folder, assets,
    devices::pin,
    hears, item, picture, pictured, put, record, refusal,
};
use crate::{
    files::{File, Given},
    waiting::Wish,
    web::points,
    words::Words,
};
use api::{
    ThreadId, Time,
    composer::Named,
    messages::{Attachment, Kind},
};
use serde_json::json;
use std::{fs, path::PathBuf};

pub(super) fn wait<T>(job: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(job)
}

/// One that came while the core was away.
pub(super) fn given(name: &str) -> File {
    let mut file = File::coming(name.into(), false);
    file.wait(Given::Bytes(name.into(), b"hello".to_vec()).read().unwrap());
    file
}

impl Folder {
    pub(super) fn unsent(&self) -> PathBuf {
        self.0.join("unsent.json")
    }

    /// The one that the app of before had.
    pub(super) fn old(&self) -> PathBuf {
        self.0.join("window-unsaved.json")
    }

    /// The same a moment after something changed, while the core is there.
    pub(super) fn keeps(&self, drafts: &mut Drafts, now: f64) {
        [now, now + 0.5].into_iter().for_each(|now| self.holds(drafts, now, false));
    }

    /// The window goes.
    pub(super) fn leaves(&self, drafts: &mut Drafts) {
        drafts.leave();
        drafts.writes_again();
        self.holds(drafts, f64::MAX, true);
    }

    /// The disk has it once this is over.
    pub(super) fn holds(&self, drafts: &mut Drafts, now: f64, is_away: bool) {
        if let Ok(keep) = drafts.holds(now, is_away) {
            assert!(wait(keep.write(&self.unsent())));
        }
    }

    /// What the window before left there goes in this one. Its files are read again.
    pub(super) fn gives_back(&self, drafts: &mut Drafts) {
        self.gives(drafts.left(), drafts);
        // Nothing of what the core had is there, until a test gives it.
        drafts.knew(Vec::new());
    }

    pub(super) fn gives(&self, left: Left, drafts: &mut Drafts) {
        let all = wait(left.read(&self.unsent(), Some(&self.old())));
        for ((shown, number), given) in drafts.held(all) {
            match (given.read(), drafts.of(shown)) {
                (Ok(read), written) => written.file(number).unwrap().wait(read),
                (Err(_), written) => written.settles(number, None),
            }
        }
    }

    pub(super) fn next(&self) -> Drafts {
        let mut next = Drafts::new(&self.0);
        self.gives_back(&mut next);
        next
    }
}

pub(super) fn thread() -> Shown {
    Shown::Thread(ThreadId::new())
}

pub(super) fn writes(drafts: &mut Drafts, shown: Shown, text: &str, now: f64) {
    drafts.of(shown).text = text.into();
    drafts.of(shown).typed(now);
}

pub(super) fn sends(drafts: &mut Drafts, shown: Shown) {
    let item = drafts.of(shown).leave();
    drafts.of(shown).send(item, false);
}

/// What was sent, and what is in the box.
pub(super) fn has(drafts: &mut Drafts, shown: Shown) -> (Vec<String>, String) {
    let written = drafts.of(shown);
    (written.leaving.iter().map(|item| item.text.clone()).collect(), written.text.clone())
}

/// All that is written stays the same, but not where: the disk had it in the first project.
#[test]
fn a_draft_that_goes_to_another_project_is_there_in_the_next_window() {
    let folder = Folder::new();
    let mut drafts = folder.next();
    let [from, to] = [(); 2].map(|()| Shown::draft_of(Some(ProjectId::new())));
    writes(&mut drafts, from, "Look at this", 0.0);
    [0.0, 0.5].into_iter().for_each(|now| folder.holds(&mut drafts, now, true));
    drafts.carry(from, to);
    [1.0, 1.5].into_iter().for_each(|now| folder.holds(&mut drafts, now, true));
    let mut next = folder.next();
    assert_eq!([from, to].map(|shown| next.of(shown).text.clone()), ["", "Look at this"]);
}

/// A phone was paired with another machine, which was sent what had been written for the first one.
#[test]
fn what_was_written_for_a_machine_is_for_no_other() {
    let ([first, second], thread) = ([(); 2].map(|()| Folder::new()), thread());
    let mut drafts = first.next();
    writes(&mut drafts, thread, "Only for the first", 0.0);
    sends(&mut drafts, thread);
    writes(&mut drafts, thread, "Not sent", 1.0);
    drafts.aside.swap(Aside::place(thread, false), Some("For later".into()));
    first.leaves(&mut drafts);
    drafts.begins_elsewhere(&second.0);
    second.gives_back(&mut drafts);
    drafts.again();
    assert!(drafts.due(f64::MAX).0.is_empty());
    assert_eq!(has(&mut drafts, thread), (vec![], String::new()));
    assert!(!drafts.aside.has(&Aside::place(thread, false)));
    // It is there once the phone is of the first one again.
    second.leaves(&mut drafts);
    drafts.begins_elsewhere(&first.0);
    first.gives_back(&mut drafts);
    assert_eq!(has(&mut drafts, thread), (vec!["Only for the first".into()], "Not sent".into()));
    assert!(drafts.aside.has(&Aside::place(thread, false)));
}

pub(super) fn all_of(name: &str) -> Attachment {
    Attachment { kind: Kind::File, mime_type: "text/plain".into(), data: "aGVsbG8=".into(), name: Some(name.into()) }
}

pub(super) fn files(written: &Written) -> Vec<(Option<String>, Option<String>)> {
    let one = |file: &File| (file.waiting(None).map(|waits| waits.name), file.named().map(|named| named.asset_id));
    written.files.iter().map(one).collect()
}

/// The core stood still as the window went: the file was nowhere.
#[test]
fn a_file_that_the_core_never_said_it_took_is_there_in_the_next_window() {
    let (folder, project) = (Folder::new(), Some(ProjectId::new()));
    let mut drafts = folder.next();
    let shown = Shown::Unsent(Unsent::new("other".into(), project));
    let mut file = File::coming("a.txt".into(), false);
    file.comes(all_of("a.txt"), false);
    assert!(file.gives().is_some());
    drafts.of(shown).files.push(file);
    folder.keeps(&mut drafts, 0.0);
    assert!(!folder.unsent().exists(), "it is on its way");
    drafts.due(0.0);
    drafts.due(4.0);
    folder.keeps(&mut drafts, 4.0);
    assert!(folder.unsent().exists(), "the core takes too long");
    let mut next = folder.next();
    assert_eq!(files(next.of(shown)), [(Some("a.txt".into()), None)]);
}

/// The next window had the heavy one too.
#[test]
fn a_file_made_lighter_while_the_core_is_away_is_there_once() {
    let (folder, shown) = (Folder::new(), thread());
    let mut drafts = folder.next();
    let named = |id: &str| Named { asset_id: id.into(), kind: Kind::File, mime_type: "text/plain".into(), name: None };
    let written = drafts.of(shown);
    written.files = ["heavy", "other"].map(|id| File::known(named(id))).into();
    written.files[0].lightens(Some(all_of("light.txt")));
    written.typed(0.0);
    folder.leaves(&mut drafts);
    let mut next = folder.next();
    let there = [(Some("light.txt".into()), None), (None, Some("other".into()))];
    assert_eq!(files(next.of(shown)), there);
}

/// The next window took the name that the file has here for one of the core.
#[test]
fn a_file_of_what_cannot_leave_yet_is_there_in_the_next_window() {
    let (folder, shown) = (Folder::new(), Shown::draft_of(Some(ProjectId::new())));
    let mut drafts = folder.next();
    let written = drafts.of(shown);
    (written.text, written.files) = ("Look".into(), vec![given("a.txt")]);
    let prompt = written.leave();
    written.hold(&prompt);
    written.files.push(given("b.txt"));
    folder.leaves(&mut drafts);
    let mut next = folder.next();
    assert_eq!(files(next.of(shown)), ["a.txt", "b.txt"].map(|name| (Some(name.into()), None)));
    assert_eq!(next.of(shown).text, "Look");
}

/// The core took it, and its answer was lost. The next window forgot that the person did not want it any more.
#[test]
fn what_was_taken_back_before_the_core_said_so_stays_so_in_the_next_window() {
    let (folder, shown) = (Folder::new(), thread());
    let mut drafts = folder.next();
    drafts.of(shown).base = Some(Record { value: None, ..record(&key(shown).unwrap(), 1, "") });
    writes(&mut drafts, shown, "Look", 0.0);
    sends(&mut drafts, shown);
    let (letter, asked) = drafts.due(1.0).0.remove(0);
    let taken = Record { value: asked.value, ..record(&key(shown).unwrap(), 2, "") };
    drafts.kept(letter, Err(link::away()));
    let id = drafts.of(shown).leaving[0].id.clone();
    drafts.of(shown).grant(Wish::Drop(id));
    folder.leaves(&mut drafts);
    let mut next = folder.next();
    next.hear(taken);
    assert!(next.of(shown).queued.is_empty());
}

/// The words were written down alone, then sent with a file: they were in the box again too.
#[test]
fn what_was_sent_with_a_file_is_not_in_the_box_again() {
    let (folder, shown) = (Folder::new(), thread());
    let mut drafts = Drafts::new(&folder.0);
    writes(&mut drafts, shown, "Look", 0.0);
    for at in 0..10 {
        drafts.stays(f64::from(at));
        folder.holds(&mut drafts, f64::from(at), true);
    }
    assert!(folder.has_some());
    drafts.of(shown).files.push(given("a.txt"));
    sends(&mut drafts, shown);
    drafts.stays(10.0);
    for at in [10.0, 11.0] {
        folder.holds(&mut drafts, at, true);
    }
    assert_eq!(has(&mut folder.next(), shown), (vec!["Look".into()], String::new()));
}

/// The window goes while its files are being written, which nothing waits for.
#[test]
fn a_window_that_goes_writes_again_what_was_being_written() {
    let (folder, shown) = (Folder::new(), thread());
    let mut drafts = Drafts::new(&folder.0);
    writes(&mut drafts, shown, "Look", 0.0);
    drafts.of(shown).files.push(given("a.txt"));
    let cut = drafts.holds(f64::MAX, true).ok().unwrap();
    folder.leaves(&mut drafts);
    drop(cut);
    assert_eq!((folder.next().of(shown).files.len(), has(&mut folder.next(), shown).1), (1, "Look".into()));
}

/// Its words were nowhere on the disk for as long as the core was busy.
#[test]
fn a_core_that_is_there_and_busy_costs_nothing() {
    let (folder, shown) = (Folder::new(), thread());
    let mut drafts = Drafts::new(&folder.0);
    writes(&mut drafts, shown, "Look", 0.0);
    drafts.of(shown).files.push(given("a.txt"));
    for at in 1..20 {
        let now = f64::from(at);
        drafts.retry();
        for (letter, _) in drafts.due(now).0 {
            drafts.kept(letter, Err(Problem { code: code::UNAVAILABLE, ..refusal("busy") })).into_iter().for_each(drop);
        }
        folder.holds(&mut drafts, now, false);
    }
    let mut next = folder.next();
    assert_eq!((next.of(shown).files.len(), has(&mut next, shown).1), (1, "Look".into()));
}

/// Something else went just before. The message went without its file.
#[test]
fn a_message_whose_file_cannot_be_read_waits_for_the_person() {
    let (mut drafts, shown) = (Drafts::default(), thread());
    writes(&mut drafts, shown, "Look", 0.0);
    assert_eq!(drafts.due(f64::MAX).0.len(), 1);
    drafts.of(shown).files.push(given("a.txt"));
    let number = drafts.of(shown).files[0].number;
    sends(&mut drafts, shown);
    drafts.of(shown).settles(number, None);
    assert_eq!(has(&mut drafts, shown), (Vec::new(), "Look".into()));
}

/// It waited again without its file: the core was given a name that nobody knows.
#[test]
fn a_message_that_is_not_changed_after_all_keeps_its_file() {
    type Leaves = fn(&mut Written);
    let ways: [(Leaves, bool); 5] = [
        (Written::let_go, false),
        (|written| drop(written.put_aside()), false),
        // The core takes the file while it is in the box.
        (Written::let_go, true),
        // All of it is erased.
        (
            |written| {
                written.text.clear();
                written.take_out(written.files[0].number, 0);
                written.part();
            },
            false,
        ),
        (
            |written| {
                written.take_out(written.files[0].number, 0);
                written.let_go();
            },
            true,
        ),
    ];
    for (leaves, is_taken) in ways {
        let (mut drafts, shown) = (Drafts::default(), thread());
        drafts.of(shown).files.push(given("a.txt"));
        let number = drafts.of(shown).files[0].number;
        writes(&mut drafts, shown, "Look", 0.0);
        sends(&mut drafts, shown);
        let id = drafts.of(shown).leaving[0].id.clone();
        let written = drafts.of(shown);
        written.grant(Wish::Change(id));
        assert_eq!((&*written.text, written.files.len(), written.leaving.len()), ("Look", 1, 0));
        let named = Named { asset_id: "there".into(), kind: Kind::File, mime_type: "text/plain".into(), name: None };
        let named = Some((named, written.files[0].bytes()));
        if is_taken {
            written.settles(number, named.clone());
        }
        leaves(written);
        assert!(written.is_empty() && written.is_owing() != is_taken);
        written.settles(number, named);
        let sent = drafts.due(f64::MAX).0.remove(0).1.value.unwrap().input.queued.remove(0);
        assert_eq!((&*sent.text, &*sent.attachments[0].asset_id, sent.attachments.len()), ("Look", "there", 1));
    }
}

/// The core has the file, and takes its time for the prompt.
#[test]
fn a_prompt_whose_file_the_core_just_took_is_on_the_disk() {
    let (folder, shown) = (Folder::new(), thread());
    let mut drafts = Drafts::new(&folder.0);
    writes(&mut drafts, shown, "Look", 0.0);
    drafts.of(shown).files.push(given("a.txt"));
    let number = drafts.of(shown).files[0].number;
    sends(&mut drafts, shown);
    folder.holds(&mut drafts, f64::MAX, true);
    drafts.again();
    let named = Named { kind: Kind::File, mime_type: "text/plain".into(), name: None, asset_id: "one".into() };
    drafts.of(shown).settles(number, Some((named, None)));
    drafts.of(shown).typed(10.0);
    folder.keeps(&mut drafts, 10.0);
    let mut next = folder.next();
    assert_eq!(has(&mut next, shown), (vec!["Look".into()], String::new()));
    let written = next.of(shown);
    assert_eq!((written.leaving[0].attachments.len(), written.owed.len()), (1, 0));
}

/// Two tabs in one conversation: what was sent in one of them went with the first letter written in the other.
#[test]
fn what_two_tabs_have_of_one_conversation_is_all_there() {
    let (folder, shown) = (Folder::new(), thread());
    let (mut one, mut other) = (Drafts::default(), Drafts::default());
    writes(&mut one, shown, "Sent here", 0.0);
    one.of(shown).files.push(given("a.txt"));
    sends(&mut one, shown);
    folder.holds(&mut one, f64::MAX, true);
    writes(&mut other, shown, "Written there", 0.0);
    other.of(shown).files.push(given("b.txt"));
    folder.holds(&mut other, f64::MAX, true);
    writes(&mut one, shown, "And here", 0.0);
    folder.holds(&mut one, f64::MAX, true);

    // This one has all of it from now on, also while both others are open.
    let mut next = Drafts::default();
    folder.gives_back(&mut next);
    let whole = (vec!["Sent here".into()], "Written there\nAnd here".into());
    assert_eq!(has(&mut next, shown), whole);
    assert_eq!((next.of(shown).files.len(), next.of(shown).owed.len()), (1, 1));
    writes(&mut one, shown, "And here too", 0.0);
    folder.holds(&mut one, f64::MAX, true);
    folder.holds(&mut next, f64::MAX, true);
    let mut last = Drafts::default();
    folder.gives_back(&mut last);
    assert_eq!(last.of(shown).leaving.len(), 1);
    assert!(has(&mut last, shown).1.contains("And here too"), "what it did not read stays there");
}

/// The core had what the first window wrote, which erased it since. The second one was closed before it had read that.
#[test]
fn what_was_erased_two_windows_ago_does_not_come_back() {
    let (folder, shown) = (Folder::new(), thread());
    let known = key(shown).unwrap();
    let mut drafts = Drafts::default();
    drafts.hear(record(&known, 1, "Look"));
    writes(&mut drafts, shown, "Look there", 0.0);
    assert_eq!(drafts.due(1.0).0.len(), 1);
    writes(&mut drafts, shown, "Go", 1.0);
    folder.leaves(&mut drafts);
    let mut second = Drafts::default();
    let _left = second.left();
    writes(&mut second, shown, "Then rest", 0.0);
    folder.leaves(&mut second);
    let mut next = folder.next();
    next.hear(record(&known, 2, "Look there"));
    assert_eq!(next.of(shown).text, "Go\nThen rest");
}

/// The core let go of a file and was given it again. The next window took it for one that was taken out elsewhere.
#[test]
fn a_file_that_was_given_again_stays_in_the_next_window() {
    let (folder, shown) = (Folder::new(), thread());
    let named = |id: &str| Named { kind: Kind::File, mime_type: String::new(), name: None, asset_id: id.into() };
    let mut had = record(&key(shown).unwrap(), 1, "");
    had.value.as_mut().unwrap().input.attachments.push(named("one"));
    let mut drafts = Drafts::default();
    drafts.hear(had);
    let written = drafts.of(shown);
    written.files = vec![given("one.txt")];
    let (number, bytes) = (written.files[0].number, written.files[0].bytes());
    written.settles(number, Some((named("one"), bytes)));
    writes(&mut drafts, shown, "With it", 0.0);
    folder.leaves(&mut drafts);
    let mut next = folder.next();
    folder.leaves(&mut next);
    let mut next = folder.next();
    next.hear(record(&key(shown).unwrap(), 2, ""));
    assert_eq!(next.of(shown).files.len(), 1);
}

/// The window was killed once the core had what the disk had. It went from the next one, whose box had it once more.
#[test]
fn what_went_after_it_was_written_down_does_not_come_back() {
    let (folder, shown) = (Folder::new(), thread());
    let known = record(&key(shown).unwrap(), 1, "Look");
    let mut drafts = Drafts::default();
    drafts.hear(known.clone());
    writes(&mut drafts, shown, "Look there", 0.0);
    folder.holds(&mut drafts, f64::MAX, true);
    let taken = put(&mut drafts, 2, &known.key);
    let mut next = folder.next();
    sends(&mut next, shown);
    next.hear(taken);
    assert_eq!(has(&mut next, shown), (vec!["Look there".into()], String::new()));
}

/// The core forgot what waited, and was given it again just before it was deleted: it was sent all the same.
#[test]
fn what_is_deleted_while_the_core_is_given_it_again_does_not_go() {
    let (mut drafts, shown) = (Drafts::default(), thread());
    let key = key(shown).unwrap();
    drafts.hear(record(&key, 0, ""));
    writes(&mut drafts, shown, "Not that", 0.0);
    sends(&mut drafts, shown);
    let taken = put(&mut drafts, 1, &key);
    drafts.hear(taken);
    drafts.of(shown).sent = None;
    drafts.hear(Record { updated_at: Time(9), value: None, ..record(&key, 0, "") });
    let again = put(&mut drafts, 1, &key);
    let id = drafts.of(shown).queued[0].id.clone();
    drafts.of(shown).grant(Wish::Drop(id));
    drafts.hear(Record { updated_at: Time(10), ..again });
    assert!(drafts.of(shown).queued.is_empty());
}

/// The core had it, its answer was lost and it was deleted here: it was sent all the same once another device changed the
/// box, or another tab had it to send.
#[test]
fn what_is_deleted_here_does_not_go_because_of_another() {
    let (folder, shown) = (Folder::new(), thread());
    let known = record(&key(shown).unwrap(), 1, "Look there");
    let mut drafts = Drafts::default();
    drafts.hear(known.clone());
    writes(&mut drafts, shown, "Not that", 0.0);
    sends(&mut drafts, shown);
    writes(&mut drafts, shown, "Look there", 0.0);
    folder.holds(&mut drafts, f64::MAX, true);
    let mut other = Drafts::default();
    other.hear(known);
    folder.gives_back(&mut other);
    let mut taken = put(&mut drafts, 2, &key(shown).unwrap());
    drafts.again();
    let id = drafts.of(shown).leaving[0].id.clone();
    drafts.of(shown).grant(Wish::Drop(id));
    taken.value.as_mut().unwrap().input.text = "Look".into();
    folder.leaves(&mut drafts);
    folder.leaves(&mut other);
    drafts.hear(taken.clone());
    let mut next = folder.next();
    assert!(next.of(shown).leaving.is_empty());
    next.hear(taken);
    for drafts in [&mut drafts, &mut next] {
        let written = drafts.of(shown);
        assert_eq!((written.queued.len(), &*written.text), (0, "Look"));
    }
}

/// One tab took it back and closed while the other had yet to send it: the next one found both, and let go of it.
#[test]
fn what_was_taken_back_in_one_tab_only_still_goes() {
    for is_first in [true, false] {
        let (folder, shown) = (Folder::new(), thread());
        let (mut one, mut other) = (Drafts::default(), Drafts::default());
        let known = record(&key(shown).unwrap(), 1, "Look");
        one.hear(known.clone());
        sends(&mut one, shown);
        folder.holds(&mut one, f64::MAX, true);
        other.hear(known.clone());
        folder.gives_back(&mut other);
        other.of(shown).cancel();
        writes(&mut other, shown, "Look and tell", 0.0);
        if is_first {
            folder.leaves(&mut other);
            writes(&mut one, shown, "Go", 0.0);
            folder.leaves(&mut one);
        } else {
            writes(&mut one, shown, "Go", 0.0);
            folder.leaves(&mut one);
            folder.leaves(&mut other);
        }
        let mut next = folder.next();
        next.hear(known);
        let sent = put(&mut next, 2, &key(shown).unwrap());
        hears(&mut next, shown, Ok(PutAnswer { accepted: true, record: sent.clone() }));
        next.hear(Record { revision: 3, ..sent });
        let written = next.of(shown);
        let is_there = written.text.contains("Look") || written.queued.iter().any(|item| item.text == "Look");
        assert!(is_there, "{is_first}: {:?}", written.text);
    }
}

/// Taken back in one tab and sent by the other, its words left the box with those of that one, and it was let go of too.
#[test]
fn what_one_tab_takes_back_and_the_other_sends_is_there() {
    let (folder, shown) = (Folder::new(), thread());
    let (mut one, mut other) = (Drafts::default(), Drafts::default());
    let known = record(&key(shown).unwrap(), 1, "Look");
    one.hear(known.clone());
    sends(&mut one, shown);
    folder.holds(&mut one, f64::MAX, true);
    other.hear(known);
    folder.gives_back(&mut other);
    other.of(shown).cancel();
    let text = format!("{} and tell", other.of(shown).text);
    writes(&mut other, shown, &text, 0.0);
    let from_other = put(&mut other, 2, &key(shown).unwrap());
    hears(&mut other, shown, Ok(PutAnswer { accepted: true, record: from_other.clone() }));
    one.hear(from_other);
    for (revision, text) in [(3, " and tell"), (4, " and tell me")] {
        writes(&mut one, shown, text, 0.0);
        other.hear(put(&mut one, revision, &key(shown).unwrap()));
        let written = other.of(shown);
        let waits: Vec<_> = written.queued.iter().map(|item| &*item.text).collect();
        assert_eq!((waits, &*written.text), (vec!["Look"], text));
        one.again();
    }
}

/// The core says what it has before the disk is read, or after.
#[test]
fn what_was_sent_is_not_in_the_box_again_whichever_is_read_first() {
    for is_first in [false, true] {
        let (folder, shown) = (Folder::new(), thread());
        let mut drafts = Drafts::default();
        writes(&mut drafts, shown, "Look", 0.0);
        let (letter, asked) = drafts.due(1.0).0.remove(0);
        // It took it, and was away before it said so.
        let away = link::away();
        drafts.kept(letter, Err(away));
        let record =
            Record { key: asked.key, revision: 1, updated_at: Time(1), value: asked.value, private_mode: None };
        sends(&mut drafts, shown);
        folder.holds(&mut drafts, f64::MAX, true);
        let mut next = Drafts::default();
        if is_first {
            next.hear(record.clone());
        }
        folder.gives_back(&mut next);
        next.hear(record);
        assert_eq!(has(&mut next, shown), (vec!["Look".into()], String::new()), "the core first: {is_first}");
    }
}

#[test]
fn what_was_written_for_a_conversation_that_is_deleted_goes() {
    let (folder, shown) = (Folder::new(), thread());
    let mut drafts = Drafts::default();
    writes(&mut drafts, shown, "Look", 0.0);
    folder.holds(&mut drafts, f64::MAX, true);
    let mut next = Drafts::default();
    folder.gives_back(&mut next);
    next.again();
    let (letter, _) = next.due(1.0).0.remove(0);
    let gone = Problem { data: Some(json!({ "reason": "thread-deleted" })), ..refusal("deleted") };
    assert!(next.kept(letter, Err(gone)).is_some(), "the person is told once");
    folder.holds(&mut next, f64::MAX, false);
    assert!(!folder.unsent().exists());
}

/// A window that was killed between two steps left files that no box has.
#[test]
fn files_that_no_box_has_go_with_the_next_window() {
    let (folder, shown) = (Folder::new(), thread());
    let mut drafts = Drafts::default();
    drafts.of(shown).files.push(given("a.txt"));
    folder.holds(&mut drafts, f64::MAX, true);
    let inside = folder.0.join("unsent");
    fs::create_dir_all(inside.join("left")).unwrap();
    fs::write(inside.join("left/bytes.new.json"), "hel").unwrap();
    let mut next = Drafts::default();
    folder.gives_back(&mut next);
    assert!(!inside.join("left").exists());
    assert!(next.of(shown).files[0].is_waiting(), "that of the box stays");
    next.of(shown).files.clear();
    folder.holds(&mut next, f64::MAX, false);
    assert_eq!(fs::read_dir(inside).unwrap().count(), 0);
}

#[test]
fn the_person_is_told_once_that_the_disk_does_not_take_it() {
    let (folder, shown) = (Folder::new(), thread());
    let words = Words::of("en");
    fs::create_dir_all(&folder.0).unwrap();
    // A file stands where its folder would.
    fs::write(folder.0.join("file"), "").unwrap();
    let (mut drafts, mut told) = (Drafts::default(), Vec::new());
    drafts.of(shown).files.push(given("a.txt"));
    for at in 0..30 {
        if let Ok(keep) = drafts.holds(f64::from(at), true) {
            assert!(!wait(keep.write(&folder.0.join("file/unsent.json"))));
        }
        told.extend(drafts.trouble(words));
    }
    assert_eq!(told.len(), 1, "{told:?}");
}

/// It went with a prompt that another tab took back to change it: here it was taken for one that the person took out, as
/// the box had it before.
#[test]
fn a_file_of_a_prompt_that_is_taken_back_elsewhere_is_there() {
    let shown = Shown::Thread(ThreadId::new());
    let key = key(shown).unwrap();
    for is_sent_here in [true, false] {
        let mut drafts = Drafts::default();
        drafts.hear(pictured(&key, 1, "", &["a"]));
        let prompt = if is_sent_here {
            sends(&mut drafts, shown);
            drafts.of(shown).leaving[0].clone()
        } else {
            writes(&mut drafts, shown, "Here", 0.0);
            put(&mut drafts, 2, &key);
            item("Look".into(), vec![picture("a")])
        };
        // The other one was given the same again.
        let mut waits = pictured(&key, 2, "", if is_sent_here { &["a"] } else { &[] });
        waits.value.as_mut().unwrap().input.queued = vec![prompt];
        drafts.again();
        drafts.hear(waits);
        drafts.hear(pictured(&key, 3, "", &["a"]));
        assert_eq!(assets(drafts.of(shown)), ["a"], "{is_sent_here}");
    }
}

/// One tab took it back to change it, and left it as it was after another one read the change: that one let go of it, as
/// if its box had all the words.
#[test]
fn what_waits_again_after_another_tab_read_the_change_still_waits() {
    let (folder, shown) = (Folder::new(), thread());
    let key = key(shown).unwrap();
    let mut waits = record(&key, 1, "");
    waits.value.as_mut().unwrap().input.queued = vec![item("Look there".into(), Vec::new())];
    let [mut drafts, mut other] = [(); 2].map(|()| Drafts::default());
    [&mut drafts, &mut other].into_iter().for_each(|drafts| drafts.hear(waits.clone()));
    let id = waits.value.as_ref().unwrap().input.queued[0].id.clone();
    drafts.of(shown).grant(Wish::Change(id));
    writes(&mut drafts, shown, "Look", 0.0);
    folder.holds(&mut drafts, f64::MAX, true);
    folder.gives_back(&mut other);
    let changed = put(&mut other, 2, &key);
    other.hear(changed.clone());
    assert!(other.of(shown).queued.is_empty());
    let mut again = Record { revision: 3, ..changed };
    again.value.as_mut().unwrap().input.queued = waits.value.unwrap().input.queued;
    other.hear(again);
    assert_eq!(other.of(shown).queued[0].text, "Look there");
}

/// The core took it while it was in the box to be changed, and it was left as it was: the core having it was taken for the
/// person deleting it.
#[test]
fn what_the_core_took_while_it_was_changed_waits_once_it_is_left_as_it_was() {
    let (mut drafts, shown) = (Drafts::default(), thread());
    let key = key(shown).unwrap();
    drafts.hear(record(&key, 1, ""));
    writes(&mut drafts, shown, "Look there", 0.0);
    sends(&mut drafts, shown);
    let taken = put(&mut drafts, 2, &key);
    // Its answer was lost.
    drafts.again();
    let id = drafts.of(shown).leaving[0].id.clone();
    drafts.of(shown).grant(Wish::Change(id));
    drafts.hear(taken.clone());
    assert_eq!(drafts.of(shown).text, "Look there");
    drafts.of(shown).let_go();
    let mut more = Record { revision: 3, ..taken };
    more.value.as_mut().unwrap().input.text = "Then".into();
    drafts.hear(more);
    let written = drafts.of(shown);
    let waits: Vec<_> = written.queued.iter().chain(&written.leaving).map(|item| &*item.text).collect();
    assert_eq!((waits, &*written.text), (vec!["Look there"], "Then"));
}

/// The core has it as it was: it was named as it is kept here, which nobody else knows.
#[test]
fn what_waits_there_keeps_its_file_when_that_was_made_lighter_in_the_box() {
    let (mut drafts, shown) = (Drafts::default(), thread());
    let mut waits = record(&key(shown).unwrap(), 1, "");
    waits.value.as_mut().unwrap().input.queued = vec![item("Look".into(), vec![picture("a")])];
    drafts.hear(waits);
    let written = drafts.of(shown);
    written.grant(Wish::Change(written.queued[0].id.clone()));
    written.files[0].lightens(Some(all_of("a.txt")));
    written.let_go();
    assert_eq!((&*written.queued[0].attachments[0].asset_id, written.is_owing()), ("a", false));
}

/// One tab took a prompt back and sent it anew, and the other still had it: both wait for the same file, which was there
/// once in the next window. Only the first of them learned what the core calls it.
#[test]
fn each_prompt_that_waits_for_the_same_file_has_it() {
    let settle = |written: &mut Written| {
        while let Some(file) = written.owed.first().map(|file| (file.number, file.bytes())) {
            let named =
                Named { asset_id: "there".into(), kind: Kind::File, mime_type: "text/plain".into(), name: None };
            written.settles(file.0, Some((named, file.1)));
        }
    };
    for is_dropped in [false, true] {
        let (folder, shown) = (Folder::new(), thread());
        let mut drafts = Drafts::default();
        drafts.of(shown).files.push(given("a.txt"));
        writes(&mut drafts, shown, "Look", 0.0);
        sends(&mut drafts, shown);
        folder.holds(&mut drafts, f64::MAX, true);
        let mut other = folder.next();
        let id = drafts.of(shown).leaving[0].id.clone();
        other.of(shown).grant(Wish::Change(id.clone()));
        folder.holds(&mut other, f64::MAX, true);
        folder.gives_back(&mut drafts);
        assert_eq!(drafts.of(shown).files.len(), 1, "it has what the other one goes on with");
        writes(&mut drafts, shown, "Look there", 0.0);
        sends(&mut drafts, shown);
        folder.holds(&mut drafts, f64::MAX, true);
        let mut next = folder.next();
        let written = next.of(shown);
        assert_eq!(written.leaving.len(), 2);
        if is_dropped {
            written.grant(Wish::Drop(id));
        }
        settle(written);
        let names: Vec<_> =
            written.leaving.iter().flat_map(|item| &item.attachments).map(|file| &*file.asset_id).collect();
        assert_eq!(names, vec!["there"; written.leaving.len()], "{is_dropped}");
    }
}

/// It went with a prompt, and the next window had another one before it knew: it was in the box too.
#[test]
fn a_pin_that_went_with_a_prompt_is_not_in_the_box_of_the_next_window() {
    let (folder, shown) = (Folder::new(), thread());
    let mut waits = record(&key(shown).unwrap(), 1, "");
    waits.value.as_mut().unwrap().input.more.insert(points::FIELD.into(), points::values(&pin(1)).into());
    let mut drafts = Drafts::default();
    drafts.hear(waits);
    sends(&mut drafts, shown);
    writes(&mut drafts, shown, "Then", 0.0);
    folder.holds(&mut drafts, f64::MAX, true);
    let mut next = Drafts::default();
    next.of(shown).points.before(pin(2), "");
    writes(&mut next, shown, "Now", 0.0);
    folder.gives_back(&mut next);
    let written = next.of(shown);
    let pins: Vec<_> = written.points.all().iter().map(|pin| &*pin.id).collect();
    assert_eq!((&*written.text, written.leaving.len(), pins), ("Then\nNow", 1, vec!["2"]));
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
    let mut drafts = Drafts::default();
    let [lost_key, named_key] = [lost, named].map(|shown| key(shown).unwrap());
    drafts.again();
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
