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

/// What was written down last, and when the next is.
#[derive(Default)]
pub(super) struct Mark {
    /// Nothing while that is not known.
    of: Option<u64>,
    due: Option<f64>,
    /// The core said all that it has, since it is there.
    pub is_whole: bool,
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
        let last = std::mem::take(&mut self.known_here).last;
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

    /// Puts there what the core had the last time, before it answers: from then on it is as if this window had heard it.
    /// Gives those to ask for, when the core said before the disk did that it has none of them.
    pub fn knew(&mut self, all: Vec<Record>) -> Vec<Key> {
        let (link, is_late) = (self.links, self.known_here.is_whole);
        self.known_here.last.reads.store(false, Relaxed);
        let mut asks = Vec::new();
        for record in all {
            let same = |written: &&Written| written.base.as_ref().is_some_and(|base| base.key == record.key);
            if let Some(written) = self.boxes.values().find(same) {
                // One that lost some and counted up to the same number since has a later date.
                let is_later = |base: &Record| (base.revision, record.updated_at) < (record.revision, base.updated_at);
                // What somebody wrote there since is not to bring back one that was sent long ago.
                let may = written.is_all_heard() || record.key.section == Section::Inputs || !is_old(&record);
                if written.told > 0
                    && may
                    && let Some(said) = written.base.clone().filter(is_later)
                    && let Some(shown) = self.place(&record)
                {
                    // It lost what this had, and said so before the disk did.
                    let (written, key) = (self.of(shown), record.key.clone());
                    let told = std::mem::take(&mut written.told);
                    written.base.iter_mut().for_each(|base| base.revision = 0);
                    let gone = (written.withdrawn.clone(), written.dropped.clone());
                    let unheard = std::mem::take(&mut written.unheard);
                    let waits: Vec<_> = written.queued.iter().map(|item| item.id.clone()).collect();
                    written.take(record);
                    let is_gone = |id: &String| gone.0.contains(id) || gone.1.contains(id);
                    written.queued.retain(|item| waits.contains(&item.id) || !is_gone(&item.id));
                    // What the person took back or deleted is not in the older one, and the core still has it, or will as
                    // it says what became of the last that went there.
                    (written.withdrawn, written.dropped, written.unheard) = (gone.0, gone.1, unheard);
                    self.hear(said);
                    let is_it = |written: &&mut Written| written.base.as_ref().is_some_and(|base| base.key == key);
                    self.boxes.values_mut().find(is_it).into_iter().for_each(|written| written.told = told);
                }
                continue;
            }
            let Some(shown) = self.place(&record) else { continue };
            let written = self.of(shown);
            // The core said what it has of it on this connection, be it that there is no such conversation.
            if link > 0 && written.told == link {
                continue;
            }
            if is_late && !std::mem::replace(&mut written.asked, true) {
                asks.push(record.key.clone());
            }
            written.take(record);
            written.recalled = true;
            if written.changed() {
                written.due.get_or_insert(0.0);
            }
        }
        asks
    }

    /// The core said all that it has. Gives those that it said nothing of and had before, to be asked for: it lets go of a
    /// draft some time after that was sent or deleted.
    pub fn is_whole(&mut self) -> Vec<Key> {
        self.known_here.is_whole = true;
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
