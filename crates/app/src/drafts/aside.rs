//! What a person set aside to write something else first. It is theirs until they take it back: it outlives the window, in
//! a file beside what the window keeps. The conversations that are not sent yet have one place for all of them, since the
//! one it was written in may not be there the next time.

use crate::app::Shown;
use std::{
    collections::{BTreeMap, HashMap},
    fs, io,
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
    private: HashMap<Shown, String>,
}

impl Aside {
    pub(super) fn read(folder: &Path) -> Self {
        let file = folder.join(FILE);
        let kept = fs::read(&file).ok().map(|bytes| serde_json::from_slice(&bytes));
        if let Some(Err(_)) = kept {
            let _ = fs::rename(file, folder.join(UNREAD));
        }
        Self { folder: folder.into(), kept: kept.and_then(Result::ok).unwrap_or_default(), private: HashMap::new() }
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
                let before = match text {
                    Some(text) => self.kept.insert(name, text),
                    None => self.kept.remove(&name),
                };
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
        for (place, text) in texts {
            self.kept.entry(place).or_insert(text);
        }
        self.write()
    }

    /// All of it or nothing, whatever happens meanwhile.
    fn write(&self) -> io::Result<()> {
        fs::create_dir_all(&self.folder)?;
        let new = self.folder.join(NEW);
        fs::write(&new, serde_json::to_vec(&self.kept)?)?;
        fs::rename(new, self.folder.join(FILE))
    }
}
