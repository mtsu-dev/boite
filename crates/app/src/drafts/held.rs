//! What of the boxes the core has yet to hear of, kept here until it does, because it is away, slow, or refused it: the
//! window may be closed before that. All of it is in one file, and the bytes of each file that waits beside it.

use super::{Drafts, Unsent, Written, both::both, key, unsaved, written::Sent};
use crate::{
    app::Shown,
    files::{File, Given, Waiting, Whole},
    sending::Place,
    texts::Text,
    vault,
    web::points,
    words::Words,
};
use api::{
    MessageId, Time,
    composer::{Input, Key, Queued, Record, Section, Value},
};
use serde::{Deserialize, Serialize};
use serde_json::Value as Any;
use std::{
    collections::HashSet,
    hash::{DefaultHasher, Hash, Hasher},
    io, mem,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
};

/// How long after a change that is written down, in seconds, and after it could not be.
const SOON: f64 = 0.3;
const AGAIN: f64 = 5.0;
const NOT_SAVED: Text =
    Text("What you just wrote is not saved yet: {}", "Ce que vous venez d'écrire n'est pas encore enregistré : {}");
const NOT_READ: Text = Text(
    "Something that you wrote and did not send could not be read back. It is in {}",
    "Un texte que vous n'aviez pas envoyé n'a pas pu être relu. Il est dans {}",
);

/// One box.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Held {
    /// Which window has it, and which time it wrote that down.
    #[serde(default)]
    window: String,
    #[serde(default)]
    nth: u64,
    key: Key,
    /// What the core had of it.
    base: Option<Record>,
    /// What is there, without what was sent.
    value: Option<Value>,
    leaving: Vec<Queued>,
    /// What went to the core before that went away, and which one it was to take the place of.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    went: Vec<(u64, Input)>,
    /// Those that were taken back before the core said that it has them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    withdrawn: Vec<String>,
    /// The same for those that are not wanted any more.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    dropped: Vec<String>,
    /// Those of `leaving` that were taken back once, and wait again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    resent: Vec<String>,
    /// The files of the box that it was given since `base`, by the names that it has for them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    given: Vec<String>,
    /// The files that the core was not there for, each kept beside this.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    files: Vec<Waiting>,
}

/// What tells one from all others there, and from what its window wrote of the same box since.
type Stamp = (String, u64, Key);

impl Held {
    /// What was found elsewhere: no window has it.
    pub(super) fn found(
        key: Key,
        base: Option<Record>,
        value: Option<Value>,
        (leaving, went, withdrawn): (Vec<Queued>, Vec<(u64, Input)>, Vec<String>),
    ) -> Self {
        let (window, nth) = Default::default();
        let (dropped, resent, given, files) = Default::default();
        Self { window, nth, key, base, value, leaving, went, withdrawn, dropped, resent, given, files }
    }

    fn stamp(&self) -> Stamp {
        (self.window.clone(), self.nth, self.key.clone())
    }
}

/// What was written down last, and when the next is.
#[derive(Default)]
pub(super) struct Mark {
    of: u64,
    due: Option<f64>,
    /// How many times it was.
    times: u64,
    /// Why the disk did not take it the last time, once the person was told.
    wrong: Option<String>,
    /// What the person has yet to be told.
    news: Vec<(Text, String)>,
    file: Arc<Shared>,
}

impl Mark {
    /// Something goes to the core. What is there is from before: a window that opens on it would have both.
    pub(super) const fn goes(&mut self, now: f64) {
        if self.of != 0 {
            self.due = Some(now);
        }
    }
}

/// What those that write know of the file.
struct Shared {
    /// What this window is called there: another one, in another tab, may have some there too.
    window: String,
    /// The last one did not go through.
    lost: AtomicBool,
    done: AtomicU64,
    /// What came of the last one: why the disk did not take all of it, or nothing.
    came: Mutex<Option<Option<String>>>,
    /// What the window before this one left there is being read.
    reading: AtomicBool,
    /// What was read there, which is this window's from then on.
    read: Mutex<Vec<Stamp>>,
    /// Where what could not be made out was set aside.
    unread: Mutex<Vec<PathBuf>>,
    /// Which was the last, and the files whose bytes this window has there. One at a time writes.
    last: tokio::sync::Mutex<(u64, HashSet<String>)>,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            window: MessageId::new().to_string(),
            lost: AtomicBool::default(),
            done: AtomicU64::default(),
            came: Mutex::default(),
            reading: AtomicBool::default(),
            read: Mutex::default(),
            unread: Mutex::default(),
            last: tokio::sync::Mutex::default(),
        }
    }
}

/// What the window before this one left, to be read. This one writes nothing there before that is done: on a slow disk it
/// would take its own for that of the other, and put what was sent since back in the box.
pub struct Left(Arc<Shared>);

impl Left {
    /// All that is there, also what the app of before had in a file of its own at `old`.
    pub async fn read(self, file: &Path, old: Option<&Path>) -> Vec<Held> {
        // As this window goes, it writes there too.
        let _last = self.0.last.lock().await;
        // Another window may still be writing the bytes of those that it named.
        let lock = vault::lock(file).await;
        if lock.is_held() {
            let _ = sweep(file).await;
        }
        let of_old = match old {
            // It stays there, and a person can look into it.
            Some(old) => unsaved::moves(old, file).await.unwrap_or_else(|_| Some(old.to_owned())),
            None => None,
        };
        let (all, unread) = read(file).await.unwrap_or_default();
        let unread = unread.into_iter().chain(of_old);
        self.0.unread.lock().unwrap_or_else(PoisonError::into_inner).extend(unread);
        all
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

/// Where the bytes of those that wait are, each in a folder of its own.
fn folder(file: &Path) -> PathBuf {
    file.with_extension("")
}

fn bytes(file: &Path, kept: &str) -> PathBuf {
    folder(file).join(kept).join("bytes")
}

/// Where what could not be made out is, the first time that happened or a later one.
fn unread(file: &Path, at: usize) -> PathBuf {
    file.with_extension(format!("unread-{at}.json"))
}

/// Whether it is one that this window gives, which leads nowhere else.
fn is_name(kept: &str) -> bool {
    !kept.is_empty() && kept.chars().all(|one| one.is_ascii_alphanumeric() || matches!(one, '-' | '_'))
}

/// The files whose bytes are there.
fn names<'a>(all: impl IntoIterator<Item = &'a Held>) -> HashSet<String> {
    let files = all.into_iter().flat_map(|one| &one.files);
    files.filter(|file| !file.missing).map(|file| file.kept.clone()).collect()
}

/// What is there, and where what this version cannot make out was set aside: that is not written over.
async fn list(file: &Path) -> io::Result<(Vec<Held>, Option<PathBuf>)> {
    let Some(text) = vault::read(file).await? else { return Ok(Default::default()) };
    let all: Vec<Any> = serde_json::from_slice(&text).unwrap_or_else(|_| vec![Any::Null]);
    let count = all.len();
    let mut all: Vec<Held> = all.into_iter().filter_map(|one| serde_json::from_value(one).ok()).collect();
    // Each names a folder beside this file, and nothing further.
    all.iter_mut().for_each(|one| one.files.retain(|file| is_name(&file.kept)));
    if all.len() == count {
        return Ok((all, None));
    }
    let mut at = 1;
    while let Some(known) = vault::read(&unread(file, at)).await? {
        // It is there since the last time that this was read.
        if known == text {
            return Ok((all, None));
        }
        at += 1;
    }
    vault::write(&unread(file, at), text).await?;
    Ok((all, Some(unread(file, at))))
}

/// Writes down all of it. With nothing left there is no file.
async fn write<'a>(file: &Path, all: impl Iterator<Item = &'a Held>) -> io::Result<()> {
    let all: Vec<_> = all.collect();
    if all.is_empty() {
        return vault::remove(file).await;
    }
    vault::write(file, serde_json::to_vec(&all)?).await
}

/// Puts some there that no window has yet, unless they are since the last time.
pub(super) async fn adds(file: &Path, mut found: Vec<Held>) -> io::Result<()> {
    let (all, _) = list(file).await?;
    found.retain(|one| all.iter().all(|known| known.stamp() != one.stamp()));
    if found.is_empty() { Ok(()) } else { write(file, found.iter().chain(&all)).await }
}

/// What a file holds, with the files of each box. One whose bytes cannot be read now stays there for another window.
async fn read(file: &Path) -> io::Result<(Vec<Held>, Option<PathBuf>)> {
    let (all, unread) = list(file).await?;
    let mut read = Vec::new();
    'all: for mut one in all {
        for waiting in one.files.iter_mut().filter(|file| !file.missing) {
            let Ok(bytes) = vault::read(&bytes(file, &waiting.kept)).await else { continue 'all };
            waiting.bytes = bytes;
        }
        read.push(one);
    }
    Ok((read, unread))
}

/// Lets go of the bytes that no box has, which a window that was killed could not. Another one names those that it writes
/// before they are there: so those that are there are looked for first.
async fn sweep(file: &Path) -> io::Result<()> {
    let mut there = vault::names(&folder(file)).await;
    if there.is_empty() {
        return Ok(());
    }
    let (all, _) = list(file).await?;
    there.retain(|kept| is_name(kept) && !all.iter().flat_map(|one| &one.files).any(|file| file.kept == *kept));
    // Those of what could not be made out may be good to a later version.
    let mut at = 1;
    while let Some(text) = vault::read(&unread(file, at)).await? {
        let text = String::from_utf8_lossy(&text);
        there.retain(|kept| !text.contains(kept.as_str()));
        at += 1;
    }
    there.iter().for_each(|kept| vault::forget(&folder(file).join(kept)));
    Ok(())
}

impl Keep {
    /// Writes it down there, unless a later one did. Says whether that went through.
    pub async fn write(self, file: &Path) -> bool {
        let Self { file: shared, nth, mut held } = self;
        let mut last = shared.last.lock().await;
        if last.0 > nth {
            return true;
        }
        held.iter_mut().for_each(|one| (one.window, one.nth) = (shared.window.clone(), nth));
        let read = mem::take(&mut *shared.read.lock().unwrap_or_else(PoisonError::into_inner));
        let own = &mut last.1;
        let lock = vault::lock(file).await;
        let writes = async {
            let (before, _) = list(file).await?;
            let had = names(&before);
            // Another window that took this one's place may have let go of some.
            own.retain(|kept| had.contains(kept));
            let (gone, others): (Vec<_>, Vec<_>) =
                before.into_iter().partition(|one| one.window == shared.window || read.contains(&one.stamp()));
            // What this window named may not be there yet: another write of it was cut short.
            own.extend(names(gone.iter().filter(|one| one.window != shared.window)));
            write(file, others.iter().chain(&held)).await?;
            let mut why = None;
            for waiting in held.iter_mut().flat_map(|one| &mut one.files) {
                let whole = waiting.whole.as_ref().filter(|_| !own.contains(&waiting.kept));
                let Some(whole) = whole.and_then(Whole::all) else { continue };
                match vault::write(&bytes(file, &waiting.kept), whole).await {
                    Ok(()) => drop(own.insert(waiting.kept.clone())),
                    // One that there is no room for takes nothing else with it, and has another try with the next change.
                    Err(error) => (waiting.missing, why) = (true, Some(error.to_string())),
                }
            }
            if why.is_some() {
                write(file, others.iter().chain(&held)).await?;
            }
            let still = names(others.iter().chain(&held));
            own.retain(|kept| still.contains(kept));
            had.difference(&still).for_each(|kept| vault::forget(&folder(file).join(kept)));
            io::Result::Ok(why)
        };
        let done = writes.await;
        if done.is_ok() {
            last.0 = nth;
            shared.done.store(nth, Relaxed);
        } else {
            shared.read.lock().unwrap_or_else(PoisonError::into_inner).extend(read);
        }
        // Another window that slept with the file may write over this one.
        let is_done = done.is_ok() && lock.is_held();
        if !is_done {
            shared.lost.store(true, Relaxed);
        }
        let came = done.unwrap_or_else(|error| Some(error.to_string()));
        *shared.came.lock().unwrap_or_else(PoisonError::into_inner) = Some(came);
        is_done
    }
}

/// What the core has of a box where nothing ever was.
const fn empty(key: Key) -> Record {
    Record { key, revision: 0, updated_at: Time(0), value: None, private_mode: None }
}

impl Written {
    fn held(&self, shown: Shown) -> Option<Held> {
        // Those of what cannot leave yet are before those of the box, in one row with them.
        let early: Vec<_> = self.starting().flat_map(|item| &item.attachments).collect();
        let place = |file: &File| early.iter().position(|named| file.stands_for(&named.asset_id));
        let owed = self.owed.iter().map(|file| (place(file), file));
        let here = self.files.iter().enumerate().map(|(at, file)| (Some(early.len() + at), file));
        let mut files: Vec<_> = owed.chain(here).filter_map(|(at, file)| file.waiting(at)).collect();
        files.sort_by_key(|file| file.at);
        let mut value = self.value_here(shown);
        if let Some(Value { input, .. }) = &mut value {
            input.queued.clone_from(&self.queued);
            // One that waits is there once, as it is to go.
            let early = early.iter().filter(|named| !self.owed.iter().any(|file| file.stands_for(&named.asset_id)));
            let here = self.files.iter().filter(|file| file.waiting(None).is_none()).filter_map(File::named);
            input.attachments = early.map(|named| (*named).clone()).chain(here).collect();
        }
        let went = self.puts().map(|sent| (sent.revision, sent.input.clone())).collect();
        let (window, nth) = Default::default();
        Some(Held {
            window,
            nth,
            key: key(shown)?,
            base: self.base.clone(),
            value,
            leaving: self.leaving.clone(),
            went,
            withdrawn: self.withdrawn.clone(),
            dropped: self.dropped.clone(),
            resent: self.resent.clone(),
            given: self
                .files
                .iter()
                .filter(|file| file.is_given)
                .filter_map(File::named)
                .map(|it| it.asset_id)
                .collect(),
            files,
        })
    }

    /// The same for as long as nothing of it changes.
    fn mark(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.whole().hash(&mut hasher);
        self.queued.iter().chain(&self.leaving).for_each(|item| item.id.hash(&mut hasher));
        self.points.all().iter().for_each(|pin| pin.id.hash(&mut hasher));
        (self.queued.len(), self.points.all().len()).hash(&mut hasher);
        self.base.as_ref().map(|record| record.revision).hash(&mut hasher);
        serde_json::to_string(&self.choice).unwrap_or_default().hash(&mut hasher);
        (self.worktree, super::queue::failed(&self.queued)).hash(&mut hasher);
        self.named().for_each(|file| file.asset_id.hash(&mut hasher));
        self.files
            .iter()
            .chain(&self.owed)
            .filter_map(|file| file.waiting(None))
            .for_each(|file| file.kept.hash(&mut hasher));
        hasher.finish().max(1)
    }

    /// The box as it was in the window that wrote this down, and what is to be read of its files.
    fn of_before(held: Held) -> (Self, Vec<(u64, Given)>) {
        let Held { key, base, value, leaving, went, withdrawn, dropped, resent, given, files, .. } = held;
        let own = Record { value, ..empty(key) };
        let mut before = Self { base, leaving, withdrawn, dropped, resent, ..Self::default() };
        (before.choice, before.worktree) = (Self::chosen(Some(&own)), Self::isolated(Some(&own)));
        // The last one is the first to be looked at.
        let went = went.into_iter().rev();
        before.unheard =
            went.map(|(revision, input)| Sent { number: 0, link: 0, revision, input, now: None }).collect();
        if let Some(value) = own.value {
            // It may have gone just after it was written down.
            let revision = before.base.as_ref().map_or(0, |base| base.revision);
            let whole = serde_json::to_value(&value.input).ok();
            let is_known = |sent: &Sent| sent.revision == revision && serde_json::to_value(&sent.input).ok() == whole;
            if !before.unheard.iter().any(is_known) {
                before.unheard.push(Sent { number: 0, link: 0, revision, input: value.input.clone(), now: None });
            }
            before.dated(&value.input.more, value.draft.as_ref());
            before.points.before(points::read(&value.input.more), &value.input.text);
            before.files = value.input.attachments.into_iter().map(File::known).collect();
            before.files.iter_mut().for_each(|file| file.is_given = given.iter().any(|name| file.is(name)));
            (before.text, before.queued) = (value.input.text, value.input.queued);
        }
        let mut reads = Vec::new();
        for waiting in files {
            let at = waiting.at;
            let (file, given) = File::waited(waiting);
            reads.push((file.number, given));
            match at {
                Some(at) => before.files.insert(at.min(before.files.len()), file),
                None => before.owed.push(file),
            }
        }
        (before, reads)
    }

    /// Puts what was here together with what the core said and the person wrote meanwhile, as if another device had
    /// written it. It may be what another window has of it too, with `again`. Gives the files that are to be read again.
    fn put_back(&mut self, shown: Shown, held: Held, again: bool) -> Vec<(u64, Given)> {
        let (mut before, mut reads) = Self::of_before(held);
        // One that a window let go of is not sent by the other.
        self.dropped.iter().for_each(|id| before.drop(id));
        before.dropped.iter().for_each(|id| self.drop(id));
        reads.retain(|(number, _)| before.has_file(*number));
        // The core may say yet that it has them.
        let (gone, dropped) = (before.withdrawn.clone(), before.dropped.clone());
        // What the core said since it was written down.
        match (&self.base, &before.base) {
            (None, Some(base)) => self.take(base.clone()),
            (Some(known), Some(base)) if known.revision < base.revision && known.updated_at < base.updated_at => {
                self.take(base.clone());
            }
            // The core forgot that box since, and may have written it down again.
            (Some(known), Some(base))
                if known.revision < base.revision
                    || known.revision == base.revision && known.updated_at != base.updated_at =>
            {
                before.begins_anew();
            }
            _ => {}
        }
        if let Some(known) = &self.base {
            before.take(known.clone());
        }

        let was = self.input().map_or_else(String::new, |input| input.text.clone());
        let is_sent = |all: &[Queued], text: &str| again && all.iter().any(|item| item.text == text.trim());
        if is_sent(&self.leaving, &before.text) {
            before.text.clone_from(&was);
        } else if is_sent(&before.leaving, &self.text) {
            self.text.clone_from(&was);
        }
        if before.text.is_empty() {
            // It was sent or erased, also when it was still here to be gone on with.
            self.text = both(&was, &self.text, "").unwrap_or_else(|| mem::take(&mut self.text));
        }
        let mut value = before.value(shown);
        if let Some(Value { input, .. }) = &mut value {
            input.queued.clone_from(&before.queued);
            input.attachments = before.files.iter().filter_map(File::goes_as).collect();
        }
        let (key, revision) = match (key(shown), &self.base) {
            (Some(key), base) => (key, base.as_ref().map_or(1, |base| base.revision + 1)),
            _ => return Vec::new(),
        };
        // Nothing of it went from here, and the core has yet to hear of it.
        let (sent, unheard) = (self.sent.take(), mem::take(&mut self.unheard));
        let (base, has_some) = (self.base.clone(), !self.files.is_empty());
        let (withdrawn, own_dropped) = (self.withdrawn.clone(), self.dropped.clone());
        self.take(Record { revision, value, ..empty(key) });
        (self.base, self.sent, self.unheard) = (base, sent, unheard);
        (self.withdrawn, self.dropped) = (withdrawn, own_dropped);
        self.withdrawn.extend(gone);
        self.dropped.extend(dropped);
        // Those of the window that wrote before this one went first.
        self.unheard.splice(0..0, before.unheard);
        // Those that wait stand there by the name that they have here.
        for file in before.files {
            // The core does not have it in this box yet.
            let is_same = |own: &&mut File| file.is_given && file.named().is_some_and(|named| own.is(&named.asset_id));
            self.files.iter_mut().filter(is_same).for_each(|own| own.is_given = true);
            let is_it = |own: &File| own.named().is_some_and(|named| file.stands_for(&named.asset_id));
            match self.files.iter_mut().find(|own| is_it(own)) {
                Some(own) => (*own, self.joined) = (file, self.joined || has_some),
                None => reads.retain(|(number, _)| *number != file.number),
            }
        }
        let waits: Vec<_> = self.queued.iter().chain(&self.leaving).map(|item| item.id.clone()).collect();
        self.resent.extend(before.resent);
        // They were sent before those of this window.
        self.leaving.splice(0..0, before.leaving.into_iter().filter(|item| !waits.contains(&item.id)));
        for file in before.owed {
            if self.lacks(&file) {
                self.owed.push(file);
            } else {
                reads.retain(|(number, _)| *number != file.number);
            }
        }
        // Taken back in one window, and still to be sent by the other: that one has the words.
        let waits: Vec<_> = self.queued.iter().chain(&self.leaving).map(|item| &item.id).collect();
        self.withdrawn.retain(|id| !waits.contains(&id));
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
        let mark = &mut self.kept_here;
        match mark.file.came.lock().unwrap_or_else(PoisonError::into_inner).take() {
            Some(Some(why)) if mark.wrong.as_ref() != Some(&why) => {
                mark.news.push((NOT_SAVED, why.clone()));
                mark.wrong = Some(why);
            }
            Some(None) => mark.wrong = None,
            _ => {}
        }
        if mark.file.lost.swap(false, Relaxed) {
            (mark.of, mark.due) = (1, Some(now + AGAIN));
        }
        let known = mark.of != 0;
        let counts = |(shown, written): &(&Shown, &Written)| {
            let private = written.private || matches!(shown, Shown::Unsent(Unsent { incognito: true, .. }));
            let has_bytes = written.has_bytes();
            let changed = || written.is_unsure() || written.sent.is_some() || has_bytes || written.has_flight();
            // A core that is there may be too busy for a file, or not answer for long.
            let is_late = has_bytes || written.is_lost;
            let is_only_here = !written.leaving.is_empty() || (is_away || known || is_late) && changed();
            !private && !written.is_gone && !written.answers && is_only_here
        };
        let of = self.boxes.iter().filter(counts).fold(0, |all: u64, (shown, written)| {
            let mut hasher = DefaultHasher::new();
            (shown, written.mark()).hash(&mut hasher);
            all.wrapping_add(hasher.finish())
        });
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

    /// The window goes, and what is being written may go with it: all of it is to be written once more.
    pub fn writes_again(&mut self) {
        let mark = &mut self.kept_here;
        mark.of = if mark.times > mark.file.done.load(Relaxed) { 1 } else { mark.of.min(1) };
    }

    /// Puts there what the page before this one held. Gives the files that are to be read again.
    pub fn held(&mut self, all: Vec<Held>) -> Vec<(Place, Given)> {
        let (mut reads, mut known) = (Vec::new(), HashSet::new());
        // What was written last is what the others are put before.
        for held in all.into_iter().rev() {
            // It is to be written down again, or no more.
            self.kept_here.of = 1;
            let read = &self.kept_here.file.read;
            read.lock().unwrap_or_else(PoisonError::into_inner).push(held.stamp());
            let had = held.base.as_ref().and_then(|base| base.value.clone());
            let record = Record { value: held.value.clone().or(had), ..empty(held.key.clone()) };
            // One that was emptied before the core said that it has it says nothing of where it begins.
            let anywhere = || Shown::Unsent(Unsent::known(record.key.id.clone(), None));
            let is_draft = record.key.section == Section::Drafts;
            if let Some(shown) = self.place(&record).or_else(|| is_draft.then(anywhere)) {
                let files = self.of(shown).put_back(shown, held, !known.insert(shown));
                reads.extend(files.into_iter().map(|(number, given)| ((shown, number), given)));
            }
        }
        // A later one may have let go of what goes with some.
        reads.retain(|((shown, number), _)| self.of(*shown).has_file(*number));
        reads
    }

    /// What went wrong on the disk, to be told once.
    pub fn trouble(&mut self, words: &Words) -> Vec<String> {
        let mark = &mut self.kept_here;
        let unread = mem::take(&mut *mark.file.unread.lock().unwrap_or_else(PoisonError::into_inner));
        // Nobody can look into what a browser keeps.
        let unread = unread.into_iter().filter(|_| !cfg!(target_arch = "wasm32"));
        mark.news.extend(unread.map(|place| (NOT_READ, place.display().to_string())));
        mark.news.drain(..).map(|(what, why)| words.fill(what, why)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
}
