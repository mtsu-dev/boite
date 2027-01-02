use super::*;
use crate::files::Whole;
use api::{composer::Named, messages::Attachment};
use std::{env, fs, path::PathBuf, process, slice};

fn one(id: &str, base: u64) -> Held {
    let key = Key { section: Section::Inputs, id: id.into() };
    let base = Some(Record { revision: base, ..empty(key.clone()) });
    let (window, nth) = Default::default();
    Held { window, nth, ..Held::found(key, base, None, Default::default()) }
}

fn there(file: &Path) -> Vec<(String, u64)> {
    let known = |one: Held| (one.key.id, one.base.map_or(0, |base| base.revision));
    wait(read(file)).unwrap().0.into_iter().map(known).collect()
}

fn wait<T>(job: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(job)
}

fn folder(name: &str) -> PathBuf {
    let folder = env::temp_dir().join(format!("boite-held-{name}-{}", process::id()));
    fs::create_dir_all(&folder).unwrap();
    folder
}

fn keep(file: &Arc<Shared>, nth: u64, held: &[Held]) -> Keep {
    Keep { file: file.clone(), nth, held: held.to_vec() }
}

/// Two tabs of a browser have one file: what one of them wrote took the place of what the other had there.
#[test]
fn two_windows_keep_what_each_has() {
    let folder = folder("two");
    let file = folder.join("unsent.json");
    let (here, other) = (Arc::default(), Arc::default());
    assert!(wait(keep(&here, 1, &[one("a", 1)]).write(&file)));
    assert!(wait(keep(&other, 1, &[one("b", 1)]).write(&file)));
    assert_eq!(there(&file), [("a".into(), 1), ("b".into(), 1)]);
    assert!(wait(keep(&here, 2, &[]).write(&file)), "the core has it");
    assert_eq!(there(&file), [("b".into(), 1)]);
    // The next window takes over what it reads there.
    let next = Arc::<Shared>::default();
    next.read.lock().unwrap().push(wait(read(&file)).unwrap().0[0].stamp());
    assert!(wait(keep(&next, 1, &[]).write(&file)));
    assert!(!file.exists());
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn what_is_written_late_is_not_what_stays() {
    let folder = folder("late");
    let (file, shared) = (folder.join("unsent.json"), Arc::default());
    assert!(wait(keep(&shared, 2, slice::from_ref(&one("a", 2))).write(&file)));
    assert!(wait(keep(&shared, 1, &[one("a", 1)]).write(&file)));
    assert_eq!(there(&file), [("a".into(), 2)]);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn what_cannot_be_made_out_is_set_aside() {
    let folder = folder("unread");
    let file = folder.join("unsent.json");
    fs::write(&file, "[{\"of\":\"a later version\"}]").unwrap();
    assert!(wait(keep(&Arc::default(), 1, &[one("a", 1)]).write(&file)));
    assert_eq!(there(&file), [("a".into(), 1)]);
    assert_eq!(fs::read_to_string(folder.join("unsent.unread-1.json")).unwrap(), "[{\"of\":\"a later version\"}]");
    fs::remove_dir_all(folder).unwrap();
}

/// A message that was sent while the core was away left once it was back, and was in the box again too.
#[test]
fn a_window_does_not_take_its_own_for_what_the_one_before_left() {
    let folder = folder("left");
    let file = folder.join("unsent.json");
    let mut drafts = Drafts::default();
    let left = drafts.left();
    let written = drafts.of(Shown::Thread(api::ThreadId::new()));
    written.text = "Begin with this".into();
    written.typed(0.0);
    assert_eq!(drafts.holds(0.0, true).err(), Some(Some(SOON)));
    assert_eq!(drafts.holds(1.0, true).err(), Some(Some(SOON)), "it is still being read");
    assert!(wait(left.read(&file, None)).is_empty());
    assert!(wait(drafts.holds(2.0, true).ok().unwrap().write(&file)));
    assert_eq!(there(&file).len(), 1);
    fs::remove_dir_all(folder).unwrap();
}

/// It was taken for written, and nothing tried again.
#[test]
fn what_could_not_be_written_is_tried_again() {
    let folder = folder("lost");
    // A file stands where its folder would.
    fs::write(folder.join("file"), "").unwrap();
    let mut drafts = Drafts::default();
    let shown = Shown::Thread(api::ThreadId::new());
    drafts.of(shown).text = "hello".into();
    drafts.of(shown).typed(0.0);
    assert_eq!(drafts.holds(0.0, true).err(), Some(Some(SOON)));
    let keep = drafts.holds(1.0, true).ok().unwrap();
    assert_eq!(drafts.holds(1.1, true).err(), Some(None), "it is on its way");
    assert!(!wait(keep.write(&folder.join("file/unsent.json"))));
    assert_eq!(drafts.holds(2.0, true).err(), Some(Some(AGAIN)));
    let keep = drafts.holds(8.0, true).ok().unwrap();
    assert!(wait(keep.write(&folder.join("unsent.json"))));
    assert_eq!(there(&folder.join("unsent.json")).len(), 1);
    fs::remove_dir_all(folder).unwrap();
}

/// The core was not there for it, and it was gone.
#[test]
fn a_file_that_waits_is_there_in_the_next_window() {
    let folder = folder("waits");
    let file = folder.join("unsent.json");
    let shown = Shown::Thread(api::ThreadId::new());
    let mut drafts = Drafts::default();
    let mut given = File::coming("notes.txt".into(), false);
    given.wait(Given::Bytes("notes.txt".into(), b"hello".to_vec()).read().unwrap());
    drafts.of(shown).files.push(given);
    assert!(wait(drafts.holds(f64::MAX, true).ok().unwrap().write(&file)));

    let mut next = Drafts::default();
    let (place, given) = next.held(wait(read(&file)).unwrap().0).remove(0);
    let (all, came) = (next.of(shown), || given.clone().read().unwrap());
    assert_eq!((place, Whole::from(came()).all()), ((shown, all.files[0].number), Some(b"hello".to_vec())));
    // The core is still away, then takes it.
    all.files[0].wait(came());
    assert!(all.files[0].is_waiting());
    all.files[0].goes();
    assert!(!all.files[0].is_waiting(), "it is on its way");
    next.of(shown).files.clear();
    next.hear(Record { revision: 1, ..empty(key(shown).unwrap()) });
    assert!(wait(next.holds(f64::MAX, false).ok().unwrap().write(&file)));
    let left = fs::read_dir(folder.join("unsent")).unwrap().flatten();
    assert!(!file.exists() && left.flat_map(|one| fs::read_dir(one.path()).unwrap()).next().is_none());
    fs::remove_dir_all(folder).unwrap();
}

/// There was no room for the bytes of a file, and nothing else was written either. The prompt then left without it.
#[test]
fn a_file_there_is_no_room_for_costs_nothing_else() {
    let folder = folder("room");
    let file = folder.join("unsent.json");
    // A file stands where its folder would.
    fs::write(folder.join("unsent"), "").unwrap();
    let shown = Shown::Thread(api::ThreadId::new());
    let mut drafts = Drafts::default();
    let mut given = File::coming("a.txt".into(), false);
    given.wait(Given::Bytes("a.txt".into(), b"hello".to_vec()).read().unwrap());
    let written = drafts.of(shown);
    (written.text, written.files) = ("Look".into(), vec![given]);
    let item = written.leave();
    written.send(item, false);
    written.text = "Then this".into();
    assert!(wait(drafts.holds(f64::MAX, true).ok().unwrap().write(&file)));

    let mut next = Drafts::default();
    let (place, given) = next.held(wait(read(&file)).unwrap().0).remove(0);
    assert!(given.read().is_err(), "the person is told");
    next.of(shown).settles(place.1, None);
    let written = next.of(shown);
    assert_eq!((&*written.text, written.leaving.len(), written.files.len()), ("Look\nThen this", 0, 0));
    fs::remove_dir_all(folder).unwrap();
}

/// The core had all of a large one, and was gone before it said how it calls it.
#[test]
fn a_file_that_the_core_has_already_is_named_again() {
    let folder = folder("sent");
    let file = folder.join("unsent.json");
    let shown = Shown::Thread(api::ThreadId::new());
    let mut drafts = Drafts::default();
    let mut given = File::coming("film.mp4".into(), false);
    let (kind, data) = (api::messages::Kind::File, "upload:one:9000000".to_string());
    let sent = Attachment { kind, mime_type: "video/mp4".into(), data, name: Some("film.mp4".into()) };
    given.wait(Whole { file: sent.into(), bytes: None });
    drafts.of(shown).files.push(given);
    assert!(wait(drafts.holds(f64::MAX, true).ok().unwrap().write(&file)));
    let mut next = Drafts::default();
    let given = next.held(wait(read(&file)).unwrap().0).remove(0).1;
    assert_eq!(given.read().unwrap().file.data, "upload:one:9000000");
    // That window goes too, before it has read it.
    next.of(shown).text = "Look".into();
    assert!(wait(next.holds(f64::MAX, true).ok().unwrap().write(&file)));
    let given = Drafts::default().held(wait(read(&file)).unwrap().0).remove(0).1;
    assert_eq!(given.read().unwrap().file.data, "upload:one:9000000");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_file_is_only_looked_for_beside_the_others() {
    let folder = folder("beside");
    let file = folder.join("unsent.json");
    let mut drafts = Drafts::default();
    for name in ["one.txt", "other.txt"] {
        let mut given = File::coming(name.into(), false);
        given.wait(Given::Bytes(name.into(), b"hello".to_vec()).read().unwrap());
        drafts.of(Shown::Thread(api::ThreadId::new())).files.push(given);
    }
    assert!(wait(drafts.holds(f64::MAX, true).ok().unwrap().write(&file)));
    let kept = wait(read(&file)).unwrap().0.remove(0).files.remove(0).kept;
    let text = fs::read_to_string(&file).unwrap().replace(&kept, "../elsewhere");
    fs::write(&file, text).unwrap();
    let left: Vec<_> = wait(read(&file)).unwrap().0.into_iter().map(|one| one.files.len()).collect();
    assert_eq!(left, [0, 1]);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_worktree_that_is_wanted_is_written_down_like_the_words() {
    let mut drafts = Drafts::default();
    let shown = Shown::draft_of(Some(api::ProjectId::new()));
    drafts.of(shown).text = "Look".into();
    assert!(drafts.holds(f64::MAX, true).is_ok());
    assert!(drafts.holds(f64::MAX, true).is_err(), "it has that");
    drafts.of(shown).isolate(true);
    assert!(drafts.holds(f64::MAX, true).is_ok());
}

/// Sent while the core was away, a prompt leaves with its file, and not before that is there.
#[test]
fn a_prompt_waits_for_its_file() {
    let folder = folder("owed");
    let file = folder.join("unsent.json");
    let shown = Shown::Thread(api::ThreadId::new());
    let give = |drafts: &mut Drafts| {
        let mut given = File::coming("a.txt".into(), false);
        given.wait(Given::Bytes("a.txt".into(), b"hello".to_vec()).read().unwrap());
        drafts.of(shown).files.push(given);
        let item = drafts.of(shown).leave();
        drafts.of(shown).send(item.clone(), false);
        item
    };
    let mut drafts = Drafts::default();
    drafts.of(shown).text = "Look".into();
    let item = give(&mut drafts);
    assert!(wait(drafts.holds(f64::MAX, true).ok().unwrap().write(&file)));

    let mut next = Drafts::default();
    let (place, given) = next.held(wait(read(&file)).unwrap().0).remove(0);
    next.of(shown).asked = true;
    assert!(next.due(f64::MAX).0.is_empty(), "the core has yet to be given the file");
    assert!(!next.is_reading(), "a window that closes waits for what is on the disk");
    next.of(shown).file(place.1).unwrap().wait(given.read().unwrap());
    let named = Named { asset_id: "there".into(), ..item.attachments[0].clone() };
    next.holding(place.1).unwrap().settles(place.1, Some((named, None)));
    let sent = next.due(f64::MAX).0.remove(0).1.value.unwrap().input.queued.remove(0);
    assert_eq!((&*sent.text, &*sent.attachments[0].asset_id, sent.attachments.len()), ("Look", "there", 1));

    // Taken back, or refused, it is in the box again.
    let mut drafts = Drafts::default();
    let item = give(&mut drafts);
    drafts.of(shown).grant(crate::waiting::Wish::Change(item.id));
    let written = drafts.of(shown);
    assert!(written.files[0].is_waiting() && written.owed.is_empty() && written.can_wait());
    give(&mut drafts);
    let written = drafts.of(shown);
    let number = written.owed[0].number;
    written.settles(number, None);
    assert!(written.leaving.is_empty() && written.owed.is_empty() && written.files.len() == 1, "without that one");
    fs::remove_dir_all(folder).unwrap();
}
