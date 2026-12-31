//! The boxes as the core has them, kept here for when it is away: the window that opens then shows what was written there
//! before, as the one that heard of it did.

use super::{Drafts, Written};
use crate::vault;
use api::composer::{Input, Key, Record};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    io,
    path::Path,
};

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
}

/// Nothing when there is none, or none that this build can read.
pub async fn read(file: &Path) -> Vec<Record> {
    let read = vault::read(file).await.ok().flatten();
    read.and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

pub async fn write(file: &Path, all: &[Record]) -> io::Result<()> {
    if all.is_empty() {
        return vault::remove(file).await;
    }
    vault::write(file, serde_json::to_vec(all)?).await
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
    pub fn knows(&mut self, now: f64) -> Result<Vec<Record>, Option<f64>> {
        if !self.known_here.is_whole {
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
        Ok(self.all_known().cloned().collect())
    }

    /// Puts there what the core had the last time, before it answers: from then on it is as if this window had heard it.
    pub fn knew(&mut self, all: Vec<Record>) {
        for record in all {
            let Some(shown) = self.place(&record) else { continue };
            let written = self.of(shown);
            if written.base.is_none() {
                written.take(record);
                if written.changed() {
                    written.due.get_or_insert(0.0);
                }
            }
        }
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
