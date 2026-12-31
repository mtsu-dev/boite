//! The boxes as the core has them, kept here for when it is away: the window that opens then shows what was written there
//! before, as the one that heard of it did.

use super::{Drafts, Written, is_old};
use crate::vault;
use api::composer::{Input, Key, Record, Section};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    io,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
};
use tokio::sync::Mutex;

/// Where they are, in the folder of their machine.
pub const KNOWN: &str = "boxes.json";
/// How long after a change they are written down, in seconds. Until then the box shows as it was, and nothing is lost.
const SOON: f64 = 2.0;

/// How long the disk may take before the window goes on without it, in seconds.
const LONGEST: f64 = 5.0;

/// What was written down last, and when the next is.
#[derive(Default)]
pub(super) struct Mark {
    /// Nothing while that is not known.
    of: Option<u64>,
    due: Option<f64>,
    /// The core said all that it has, since it is there.
    pub is_whole: bool,
    /// What it said while the disk was being read, and until when that is waited for.
    pub heard: Vec<Record>,
    pub until: Option<f64>,
    is_late: bool,
    pub last: Arc<Last>,
}

/// Which write is the last that was asked for. They go to the disk in no order.
#[derive(Default)]
pub(super) struct Last {
    nth: AtomicU64,
    /// The last one that is on the disk.
    done: AtomicU64,
    writes: Mutex<()>,
    /// What is there is being read, and may be all that is left of a box.
    pub reads: AtomicBool,
}

/// What the core has, to be written down.
pub struct Known {
    last: Arc<Last>,
    nth: u64,
    pub(super) all: Vec<Record>,
}

impl Known {
    /// Writes it down there, unless there is a later one.
    pub async fn write(self, file: &Path) -> io::Result<()> {
        let _one = self.last.writes.lock().await;
        if self.last.nth.load(Relaxed) != self.nth {
            return Ok(());
        }
        if self.all.is_empty() {
            vault::remove(file).await?;
        } else {
            vault::write(file, serde_json::to_vec(&self.all)?).await?;
        }
        self.last.done.store(self.nth, Relaxed);
        Ok(())
    }
}

/// Nothing when there is none, or none that this build can read.
pub async fn read(file: &Path) -> Vec<Record> {
    let read = vault::read(file).await.ok().flatten();
    read.and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

impl Written {
    /// What the core has of it, when that is something and may be kept.
    fn known(&self) -> Option<&Record> {
        let has_some = |input: &Input| {
            let is_bare = input.text.is_empty() && input.attachments.is_empty() && input.queued.is_empty();
            !is_bare || !crate::web::points::read(&input.more).is_empty()
        };
        let base = self.base.as_ref().filter(|_| !self.is_private() && !self.is_gone)?;
        base.value.as_ref().is_some_and(|value| has_some(&value.input)).then_some(base)
    }
}

impl Drafts {
    fn all_known(&self) -> impl Iterator<Item = &Record> {
        self.boxes.values().filter_map(Written::known)
    }

    fn mark(&self) -> u64 {
        self.all_known().fold(0, |all: u64, record| {
            let mut hasher = DefaultHasher::new();
            (&record.key.id, record.revision, record.updated_at.0).hash(&mut hasher);
            all.wrapping_add(hasher.finish())
        })
    }

    /// What to write down now, or in how many seconds that is. Nothing before the core said all that it has: what is there
    /// is more than that.
    pub fn knows(&mut self, now: f64) -> Result<Known, Option<f64>> {
        if !self.known_here.is_whole || self.known_here.last.reads.load(Relaxed) {
            return Err(None);
        }
        let of = Some(self.mark());
        if of == self.known_here.of {
            self.known_here.due = None;
            return Err(None);
        }
        let due = *self.known_here.due.get_or_insert(now + SOON);
        if now < due {
            return Err(Some(due - now));
        }
        (self.known_here.of, self.known_here.due) = (of, None);
        let last = self.known_here.last.clone();
        Ok(Known { nth: last.nth.fetch_add(1, Relaxed) + 1, last, all: self.all_known().cloned().collect() })
    }

    /// Nothing of it is written down from now on: that machine let go of this device, or this device of it. Gives what
    /// takes the file away, for one that was being written.
    pub fn knows_no_more(&mut self) -> Known {
        self.boxes.retain(|_, written| !written.recalled || !written.is_all_heard());
        // One that was let in again writes after this.
        let last = std::mem::take(&mut self.known_here).last;
        last.reads.store(false, Relaxed);
        self.known_here.last = last.clone();
        Known { nth: last.nth.fetch_add(1, Relaxed) + 1, last, all: Vec::new() }
    }

    /// What the core had is being read, and still wanted.
    pub fn recalls(&self) -> bool {
        self.known_here.last.reads.load(Relaxed)
    }

    /// The window goes, and what is being written may go with it.
    pub(super) fn knows_again(&mut self) {
        let last = &self.known_here.last;
        if last.done.load(Relaxed) != last.nth.load(Relaxed) {
            self.known_here.of = None;
        }
    }

    /// Holds what the core says for as long as the disk is being read: what that has is older, and goes first.
    pub(super) fn waits_for_disk(&mut self, record: Record) -> Option<Record> {
        if !self.is_held() {
            return Some(record);
        }
        self.known_here.heard.push(record);
        None
    }

    /// What the core says of the boxes waits for the disk.
    pub fn is_held(&self) -> bool {
        self.recalls() && !self.known_here.is_late
    }

    /// In how many seconds the core is given anything, while that waits for the disk. One that takes too long gives what it
    /// had after what the core said, which is then the last word.
    pub(super) fn waits_until(&mut self, now: f64) -> Option<f64> {
        if !self.is_held() || now == f64::MAX {
            return None;
        }
        let left = *self.known_here.until.get_or_insert(now + LONGEST) - now;
        if left > 0.0 {
            return Some(left);
        }
        self.known_here.is_late = true;
        self.hears_held();
        None
    }

    fn hears_held(&mut self) {
        std::mem::take(&mut self.known_here.heard).into_iter().for_each(|record| self.hear(record));
    }

    /// The box is no more, and what was held of it neither.
    pub(super) fn drops_held(&mut self, key: &Key) {
        self.known_here.heard.retain(|record| record.key != *key);
    }

    /// The core answered with this, after what was held of the same box, but for what it passed on faster.
    pub(super) fn outdates_held(&mut self, answer: &Record) {
        let is_later = |one: &Record| one.revision > answer.revision && one.updated_at > answer.updated_at;
        self.known_here.heard.retain(|one| one.key != answer.key || is_later(one));
    }

    /// Puts there what the core had the last time, as if this window had heard it, and then what it said since. Gives those
    /// to ask for.
    pub fn knew(&mut self, all: Vec<Record>) -> Vec<Key> {
        self.known_here.last.reads.store(false, Relaxed);
        for record in all {
            let link = self.links;
            // It went as the window did, or the disk took too long, and the core said what it has. What somebody wrote there
            // since is not to bring back one that was sent long ago.
            let is_over = record.key.section == Section::Drafts && is_old(&record);
            let is_left = |written: &Written| is_over && !written.is_all_heard() || link > 0 && written.told == link;
            // It is looked for by its name alone: where the disk has it begin would move it there.
            let had = self.place(&Record { value: None, ..record.clone() });
            if had.is_some_and(|had| self.boxes.get(&had).is_some_and(is_left)) {
                continue;
            }
            let Some(shown) = self.place(&record) else { continue };
            let written = self.of(shown);
            written.take(record);
            written.recalled = true;
            if written.changed() {
                written.due.get_or_insert(0.0);
            }
        }
        self.hears_held();
        if !self.known_here.is_whole {
            return Vec::new();
        }
        // The core was to be given what was written there, and that is erased by now.
        let link = self.links;
        let is_unasked =
            |written: &&mut Written| written.told != link && written.sent.is_none() && !written.is_unsure();
        self.boxes.values_mut().filter(is_unasked).for_each(|written| written.asked = false);
        self.is_whole()
    }

    /// The core said all that it has. Gives those that it said nothing of and had before, to be asked for: it lets go of a
    /// draft some time after that was sent or deleted.
    pub fn is_whole(&mut self) -> Vec<Key> {
        self.known_here.is_whole = true;
        if self.is_held() {
            return Vec::new();
        }
        let link = self.links;
        let left = |written: &&mut Written| !written.asked && written.told != link && written.known().is_some();
        let left = self.boxes.values_mut().filter(left);
        left.filter_map(|written| {
            written.asked = true;
            Some(written.base.as_ref()?.key.clone())
        })
        .collect()
    }
}
