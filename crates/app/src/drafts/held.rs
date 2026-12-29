//! What of the boxes the core has yet to hear of, kept here while it is away: the page may be closed before it is back.

use super::{Drafts, Unsent, Written, key};
use crate::{
    app::Shown,
    files::{File, Given, Read, Waiting},
    sending::Place,
    vault,
    web::points,
};
use api::{
    Time,
    composer::{Key, Queued, Record, Value},
};
use serde::{Deserialize, Serialize};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
};

/// How long after a change that is written down, in seconds, and after it could not be.
const SOON: f64 = 0.3;
const AGAIN: f64 = 5.0;

/// One box.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Held {
    key: Key,
    /// What the core had of it.
    base: Option<Record>,
    /// What is there, without what was sent.
    value: Option<Value>,
    leaving: Vec<Queued>,
    /// The files that the core was not there for, each kept beside this.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    files: Vec<Waiting>,
}

/// What was written down last, and when the next is.
#[derive(Default)]
pub(super) struct Mark {
    of: u64,
    due: Option<f64>,
    /// How many times it was.
    times: u64,
    file: Arc<Shared>,
}

/// What those that write know of the file.
#[derive(Default)]
struct Shared {
    /// The last one did not go through.
    lost: AtomicBool,
    /// What the window before this one left there is being read.
    reading: AtomicBool,
    /// What was read there, which is this window's from then on.
    read: Mutex<Vec<Key>>,
    /// Which was the last, and the boxes that this window has there. One at a time writes.
    last: tokio::sync::Mutex<(u64, Vec<Key>)>,
}

/// What the window before this one left, to be read. This one writes nothing there before that is done: on a slow disk it
/// would take its own for that of the other, and put what was sent since back in the box.
pub struct Left(Arc<Shared>);

impl Left {
    pub async fn read(self, file: &Path) -> Vec<Held> {
        read(file).await
    }
}

impl Drop for Left {
    fn drop(&mut self) {
        self.0.reading.store(false, Relaxed);
    }
}

/// All that this window has to write down.
pub struct Keep {
    file: Arc<Shared>,
    nth: u64,
    pub(super) held: Vec<Held>,
}

/// What a file has once this window has its own there: another one, in another tab, may have some there too.
fn beside(mut there: Vec<Held>, ours: &[Key], held: Vec<Held>) -> Vec<Held> {
    there.retain(|one| !ours.contains(&one.key) && held.iter().all(|own| own.key != one.key));
    there.extend(held);
    there
}

/// Where the bytes of one that waits are.
fn bytes(file: &Path, kept: &str) -> PathBuf {
    file.with_extension("").join(kept).join("bytes")
}

/// Whether it is one that this window gives, which leads nowhere else.
fn is_name(kept: &str) -> bool {
    !kept.is_empty() && kept.chars().all(|one| one.is_ascii_alphanumeric() || matches!(one, '-' | '_'))
}

/// The files whose bytes are there.
fn names(all: &[Held]) -> Vec<String> {
    all.iter().flat_map(|one| &one.files).filter(|file| !file.missing).map(|file| file.kept.clone()).collect()
}

/// What is there. What this version cannot make out is set aside, and not written over.
async fn list(file: &Path) -> io::Result<Vec<Held>> {
    let Some(text) = vault::read(file).await? else { return Ok(Vec::new()) };
    if let Ok(mut all) = serde_json::from_slice::<Vec<Held>>(&text) {
        // Each names a folder beside this file, and nothing further.
        all.iter_mut().for_each(|one| one.files.retain(|file| is_name(&file.kept)));
        return Ok(all);
    }
    vault::write(&file.with_extension("unread.json"), text).await?;
    Ok(Vec::new())
}

/// What a file holds, with the files of each box.
async fn read(file: &Path) -> Vec<Held> {
    let mut all = list(file).await.unwrap_or_default();
    for waiting in all.iter_mut().flat_map(|one| &mut one.files) {
        waiting.bytes = vault::read(&bytes(file, &waiting.kept)).await.ok().flatten();
    }
    all
}

impl Keep {
    /// Writes it down there, unless a later one did. Says whether that went through.
    pub async fn write(self, file: &Path) -> bool {
        let mut last = self.file.last.lock().await;
        if last.0 > self.nth {
            return true;
        }
        let ours: Vec<_> = self.held.iter().map(|one| one.key.clone()).collect();
        last.1.append(&mut self.file.read.lock().unwrap_or_else(PoisonError::into_inner));
        let (known, mut held) = (&last.1, self.held);
        let writes = async {
            let before = list(file).await?;
            let had = names(&before);
            for waiting in held.iter_mut().flat_map(|one| &mut one.files).filter(|one| !had.contains(&one.kept)) {
                if let Some(whole) = waiting.read.as_ref().and_then(|read| read.whole()) {
                    // One that there is no room for takes nothing else with it, and has another try with the next change.
                    waiting.missing = vault::write(&bytes(file, &waiting.kept), whole).await.is_err();
                }
            }
            let all = beside(before, known, held);
            let done = if all.is_empty() {
                vault::forget(file);
                Ok(())
            } else {
                vault::write(file, serde_json::to_vec(&all).unwrap_or_default()).await
            };
            if done.is_ok() {
                let still = names(&all);
                had.iter().filter(|kept| !still.contains(kept)).for_each(|kept| vault::forget(&bytes(file, kept)));
            }
            done
        };
        let done = vault::alone(file, writes).await;
        if done.is_err() {
            self.file.lost.store(true, Relaxed);
            return false;
        }
        *last = (self.nth, ours);
        true
    }
}

/// What the core has of a box where nothing ever was.
const fn empty(key: Key) -> Record {
    Record { key, revision: 0, updated_at: Time(0), value: None, private_mode: None }
}

impl Written {
    fn held(&self, shown: Shown) -> Option<Held> {
        let mut value = self.value(shown);
        if let Some(value) = &mut value {
            value.input.queued.clone_from(&self.queued);
        }
        let files = self.files.iter().enumerate().map(|(at, file)| (Some(at), file));
        let files = files.chain(self.owed.iter().map(|file| (None, file)));
        let files = files.filter_map(|(at, file)| file.waiting(at)).collect();
        Some(Held { key: key(shown)?, base: self.base.clone(), value, leaving: self.leaving.clone(), files })
    }

    /// The same for as long as nothing of it changes.
    fn mark(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.text.hash(&mut hasher);
        self.queued.iter().chain(&self.leaving).for_each(|item| item.id.hash(&mut hasher));
        (self.queued.len(), self.points.all().len()).hash(&mut hasher);
        self.base.as_ref().map(|record| record.revision).hash(&mut hasher);
        serde_json::to_string(&self.choice).unwrap_or_default().hash(&mut hasher);
        (self.worktree, super::queue::failed(&self.queued)).hash(&mut hasher);
        self.files.iter().filter_map(File::named).for_each(|file| file.asset_id.hash(&mut hasher));
        self.files
            .iter()
            .chain(&self.owed)
            .filter_map(|file| file.waiting(None))
            .for_each(|file| file.kept.hash(&mut hasher));
        hasher.finish().max(1)
    }

    /// Puts what was here beside what the core said meanwhile, if it did. Gives the files that are to be read again.
    fn put_back(&mut self, Held { key, base, value, leaving, files: waited }: Held) -> Vec<(u64, Given)> {
        let own = Record { value, ..empty(key) };
        let input = own.value.as_ref().map(|value| &value.input);
        let text = input.map_or("", |input| &input.text);
        let had = base
            .as_ref()
            .and_then(|record| record.value.as_ref())
            .map_or_else(String::new, |value| value.input.text.clone());
        if self.base.is_none() && self.is_blank() {
            self.queued = input.map_or_else(Vec::new, |input| input.queued.clone());
            (self.choice, self.worktree) = (Self::chosen(Some(&own)), Self::isolated(Some(&own)));
            self.base = base;
        }
        if self.text == had || self.text.is_empty() {
            self.text = text.into();
            self.points.clear();
            self.points.before(input.map_or_else(Vec::new, |input| points::read(&input.more)), text);
        } else if !self.text.contains(text) {
            self.text = format!("{text}\n{}", self.text);
        }
        let known: Vec<_> = self.files.iter().filter_map(File::named).map(|file| file.asset_id).collect();
        let files = input.into_iter().flat_map(|input| &input.attachments);
        self.files.extend(files.filter(|file| !known.contains(&file.asset_id)).cloned().map(File::known));
        let mut reads = Vec::new();
        for (at, file, given) in waited.into_iter().map(File::waited) {
            reads.push((file.number, given));
            match at {
                Some(at) => self.files.insert(at.min(self.files.len()), file),
                None => self.owed.push(file),
            }
        }
        let waits: Vec<_> = self.queued.iter().chain(&self.leaving).map(|item| item.id.clone()).collect();
        self.leaving.extend(leaving.into_iter().filter(|item| !waits.contains(&item.id)));
        self.typed(0.0);
        self.due = Some(0.0);
        reads
    }
}

impl Drafts {
    /// What is there of the window before this one.
    pub fn left(&self) -> Left {
        let file = &self.kept_here.file;
        file.reading.store(true, Relaxed);
        Left(file.clone())
    }

    /// What to write down now, or in how many seconds that is. Nothing is there to be written while the core hears of all
    /// of it as it is written.
    pub fn holds(&mut self, now: f64, is_away: bool) -> Result<Keep, Option<f64>> {
        if self.kept_here.file.lost.swap(false, Relaxed) {
            (self.kept_here.of, self.kept_here.due) = (1, Some(now + AGAIN));
        }
        let known = self.kept_here.of != 0;
        let counts = |(shown, written): &(&Shown, &Written)| {
            let private = written.private || matches!(shown, Shown::Unsent(Unsent { incognito: true, .. }));
            let changed = || written.changed() || written.files.iter().any(File::is_kept);
            !private && (!written.leaving.is_empty() || (is_away || known) && changed())
        };
        let of = self.boxes.iter().filter(counts).fold(0, |all: u64, (_, written)| all.wrapping_add(written.mark()));
        if of == self.kept_here.of {
            self.kept_here.due = None;
            return Err(None);
        }
        let due = *self.kept_here.due.get_or_insert(now + SOON);
        if now < due {
            return Err(Some(due - now));
        }
        // The window that goes has no other time for it.
        if self.kept_here.file.reading.load(Relaxed) && now < f64::MAX {
            return Err(Some(SOON));
        }
        let held = self.boxes.iter().filter(counts).filter_map(|(shown, written)| written.held(*shown)).collect();
        let mark = &mut self.kept_here;
        (mark.of, mark.due, mark.times) = (of, None, mark.times + 1);
        Ok(Keep { file: mark.file.clone(), nth: mark.times, held })
    }

    /// The files that waited for the core, now that it is there, and whether each is to leave no trace.
    pub fn goes(&mut self) -> Vec<(Place, Read, bool)> {
        let mut all = Vec::new();
        for (shown, written) in &mut self.boxes {
            let private = written.private;
            let files = written.files.iter_mut().chain(&mut written.owed);
            all.extend(files.filter_map(|file| Some(((*shown, file.number), file.goes()?, private))));
        }
        all
    }

    /// Puts there what the page before this one held. Gives the files that are to be read again.
    pub fn held(&mut self, all: Vec<Held>) -> Vec<(Place, Given)> {
        let mut reads = Vec::new();
        for held in all {
            // It is to be written down again, or no more.
            self.kept_here.of = 1;
            let read = &self.kept_here.file.read;
            read.lock().unwrap_or_else(PoisonError::into_inner).push(held.key.clone());
            let record = Record { value: held.value.clone(), ..empty(held.key.clone()) };
            if let Some(shown) = self.place(&record) {
                let files = self.of(shown).put_back(held);
                reads.extend(files.into_iter().map(|(number, given)| ((shown, number), given)));
            }
        }
        reads
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{composer::Named, messages::Attachment};
    use std::{env, fs, path::PathBuf, process, slice};

    fn one(id: &str, base: u64) -> Held {
        let key = Key { section: api::composer::Section::Inputs, id: id.into() };
        let base = Some(Record { revision: base, ..empty(key.clone()) });
        Held { key, base, value: None, leaving: Vec::new(), files: Vec::new() }
    }

    fn there(file: &Path) -> Vec<(String, u64)> {
        let known = |one: Held| (one.key.id, one.base.map_or(0, |base| base.revision));
        wait(read(file)).into_iter().map(known).collect()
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
        next.read.lock().unwrap().push(one("b", 1).key);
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
        assert_eq!(fs::read_to_string(folder.join("unsent.unread.json")).unwrap(), "[{\"of\":\"a later version\"}]");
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
        assert!(wait(left.read(&file)).is_empty());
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
        let (place, given) = next.held(wait(read(&file))).remove(0);
        let (all, came) = (next.of(shown), given.read().unwrap());
        assert_eq!((place, came.whole()), ((shown, all.files[0].number), Some(b"hello".to_vec())));
        // The core is still away, then takes it.
        all.files[0].wait(came);
        assert_eq!(next.goes().len(), 1);
        assert!(next.goes().is_empty(), "it is on its way");
        next.of(shown).files.clear();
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
        let (place, given) = next.held(wait(read(&file))).remove(0);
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
        given.wait(Read::sent(sent));
        drafts.of(shown).files.push(given);
        assert!(wait(drafts.holds(f64::MAX, true).ok().unwrap().write(&file)));
        let mut next = Drafts::default();
        let given = next.held(wait(read(&file))).remove(0).1;
        assert_eq!(given.read().unwrap().file.data, "upload:one:9000000");
        // That window goes too, before it has read it.
        next.of(shown).text = "Look".into();
        assert!(wait(next.holds(f64::MAX, true).ok().unwrap().write(&file)));
        let given = Drafts::default().held(wait(read(&file))).remove(0).1;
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
        let kept = wait(read(&file)).remove(0).files.remove(0).kept;
        let text = fs::read_to_string(&file).unwrap().replace(&kept, "../elsewhere");
        fs::write(&file, text).unwrap();
        let left: Vec<_> = wait(read(&file)).into_iter().map(|one| one.files.len()).collect();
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
        let (place, given) = next.held(wait(read(&file))).remove(0);
        next.of(shown).asked = true;
        assert!(next.due(f64::MAX).0.is_empty(), "the core has yet to be given the file");
        next.of(shown).file(place.1).unwrap().wait(given.read().unwrap());
        assert_eq!(next.goes().len(), 1);
        let named = Named { asset_id: "there".into(), ..item.attachments[0].clone() };
        next.holding(place.1).unwrap().settles(place.1, Some(named));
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
}
