//! What a person set aside to write something else first. It is theirs until they take it back: it outlives the window, in
//! a file beside what the window keeps. The conversations that are not sent yet have one place for all of them, since the
//! one it was written in may not be there the next time.

use crate::{app::Shown, disk};
use std::{
    collections::{BTreeMap, HashMap},
    io,
    path::{Path, PathBuf},
};

const FILE: &str = "window-aside.json";
const NEW: &str = "window-aside.new.json";
/// The last one that nobody could read.
const UNREAD: &str = "window-aside.unread.json";
pub const DRAFTS: &str = "drafts";

/// Where the text of a box is, once it is aside.
#[derive(Debug, PartialEq)]
pub(super) enum Place {
    File(String),
    /// Of a conversation that leaves no trace, only as long as it is open.
    Memory(Shown),
}

#[derive(Default)]
pub struct Aside {
    folder: PathBuf,
    kept: BTreeMap<String, String>,
    /// What this window put there, or took back, since it could write that down: another one has the same file.
    changed: BTreeMap<String, Option<String>>,
    private: HashMap<Shown, String>,
}

impl Aside {
    pub(super) fn read(folder: &Path) -> Self {
        let file = folder.join(FILE);
        let kept = disk::read(&file).ok().map(|bytes| serde_json::from_slice(&bytes));
        if let Some(Err(_)) = kept {
            let _ = disk::rename(file, folder.join(UNREAD));
        }
        Self { folder: folder.into(), kept: kept.and_then(Result::ok).unwrap_or_default(), ..Self::default() }
    }

    /// Reads again what is there, which another window may have changed.
    fn again(&mut self) {
        let there = disk::read(self.folder.join(FILE)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
        let Some(there) = there else { return };
        self.kept = there;
        for (name, text) in self.changed.clone() {
            self.put(name, text);
        }
    }

    fn put(&mut self, name: String, text: Option<String>) -> Option<String> {
        self.changed.insert(name.clone(), text.clone());
        match text {
            Some(text) => self.kept.insert(name, text),
            None => self.kept.remove(&name),
        }
    }

    pub(super) fn place(shown: Shown, private: bool) -> Place {
        match (shown, private) {
            (_, true) => Place::Memory(shown),
            (Shown::Thread(thread), _) => Place::File(thread.to_string()),
            _ => Place::File(DRAFTS.into()),
        }
    }

    pub(super) fn has(&self, place: &Place) -> bool {
        match place {
            Place::File(name) => self.kept.contains_key(name),
            Place::Memory(shown) => self.private.contains_key(shown),
        }
    }

    /// Puts a text there, or nothing, and gives what was there with why it could not be written down.
    pub(super) fn swap(&mut self, place: Place, text: Option<String>) -> (Option<String>, Option<String>) {
        match (place, text) {
            (Place::Memory(shown), Some(text)) => (self.private.insert(shown, text), None),
            (Place::Memory(shown), None) => (self.private.remove(&shown), None),
            (Place::File(name), text) => {
                self.again();
                let before = self.put(name, text);
                (before, self.write().err().map(|error| error.to_string()))
            }
        }
    }

    /// The conversation that left no trace goes on as this one, which may leave some.
    pub fn carry(&mut self, from: Shown, to: Shown) {
        let Some(text) = self.private.remove(&from) else { return };
        let private = matches!(to, Shown::Unsent(draft) if draft.incognito) || to.thread().is_some();
        let place = Self::place(to, private);
        let (before, _) = self.swap(place, None);
        let whole = before.map_or(text.clone(), |before| format!("{before}\n{text}"));
        self.swap(Self::place(to, private), Some(whole));
    }

    pub(super) fn forget(&mut self, shown: Shown) {
        self.private.remove(&shown);
    }

    /// Puts these beside what is there.
    pub fn add(&mut self, texts: BTreeMap<String, String>) -> io::Result<()> {
        self.again();
        for (place, text) in texts {
            if !self.kept.contains_key(&place) {
                self.put(place, Some(text));
            }
        }
        self.write()
    }

    /// All of it or nothing, whatever happens meanwhile.
    fn write(&mut self) -> io::Result<()> {
        disk::create_dir_all(&self.folder)?;
        let new = self.folder.join(NEW);
        disk::write(&new, serde_json::to_vec(&self.kept)?)?;
        disk::rename(new, self.folder.join(FILE))?;
        self.changed.clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs, process};

    /// Two tabs of a browser have one file: what one of them set aside went with the next that the other did.
    #[test]
    fn two_windows_keep_what_each_set_aside() {
        let folder = env::temp_dir().join(format!("boite-aside-two-{}", process::id()));
        fs::create_dir_all(&folder).unwrap();
        let place = |name: &str| Place::File(name.into());
        let (mut here, mut other) = (Aside::read(&folder), Aside::read(&folder));
        here.swap(place("a"), Some("mine".into()));
        other.swap(place("b"), Some("theirs".into()));
        let next = Aside::read(&folder);
        assert!(next.has(&place("a")) && next.has(&place("b")));
        // One that was taken back does not come back with the other window.
        assert_eq!(other.swap(place("a"), None).0.as_deref(), Some("mine"));
        here.swap(place("c"), Some("more".into()));
        let next = Aside::read(&folder);
        assert!(!next.has(&place("a")) && next.has(&place("b")) && next.has(&place("c")));
        fs::remove_dir_all(folder).unwrap();
    }
}
