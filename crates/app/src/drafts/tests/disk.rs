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

fn thread() -> Shown {
    Shown::Thread(ThreadId::new())
}

fn writes(drafts: &mut Drafts, shown: Shown, text: &str, now: f64) {
    drafts.of(shown).text = text.into();
    drafts.of(shown).typed(now);
}

fn sends(drafts: &mut Drafts, shown: Shown) {
    let item = drafts.of(shown).leave();
    drafts.of(shown).send(item, false);
}

/// What was sent, and what is in the box.
fn has(drafts: &mut Drafts, shown: Shown) -> (Vec<String>, String) {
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

fn all_of(name: &str) -> Attachment {
    Attachment { kind: Kind::File, mime_type: "text/plain".into(), data: "aGVsbG8=".into(), name: Some(name.into()) }
}

fn files(written: &Written) -> Vec<(Option<String>, Option<String>)> {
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
