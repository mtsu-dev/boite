//! What a person chose in the app that came before this window. That app left a copy of it in the folder of the core, by
//! the names it had there: the first opening takes each one to where the window keeps the same thing. The copy is read
//! once, and never written.

mod before;
mod boxes;
mod habits;
mod list;
mod looks;
mod panel;
mod rest;
mod texts;
mod theirs;

pub use boxes::Left;
pub use rest::{Carried, DISMISSED, GLASS, OLD_STARS, PRESENCE, STARS};

use super::{Kept, take};
use api::ThreadId;
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

const FILE: &str = "app-choices.json";
/// The app wrote no more than half of this, in bytes.
const LARGEST: u64 = 64 << 20;
/// More than all that a person writes in one place. Past it, a choice is not one.
const LONGEST: usize = 8 << 20;

#[derive(Deserialize)]
struct Copy {
    version: u32,
    /// Each as the app stored it, which is a text.
    choices: BTreeMap<String, Value>,
}

/// The choices, and what becomes of them.
struct Old {
    folder: PathBuf,
    choices: BTreeMap<String, String>,
    /// What the window keeps, as it is written down.
    whole: Value,
    /// What has no place yet.
    rest: BTreeMap<String, String>,
}

/// The same with what was chosen before, if anything was.
pub(super) fn over(kept: Kept, folder: &Path) -> Kept {
    let Some(choices) = choices(&folder.join(FILE)) else {
        return kept;
    };
    let whole = serde_json::to_value(&kept).unwrap_or_default();
    let mut old = Old { folder: folder.into(), choices, whole, rest: BTreeMap::new() };
    for part in [looks::take, list::take, habits::take, panel::take, texts::take, before::take, rest::take] {
        part(&mut old);
    }
    Carried::leave(folder, old.rest);
    serde_json::from_value(old.whole).unwrap_or(kept)
}

/// The hue of the accent that was chosen before, in degrees.
pub(super) fn hue(folder: &Path) -> Option<u16> {
    looks::hue(choices(&folder.join(FILE))?.get(looks::ACCENT)?)
}

/// What an earlier window left where it was: the order of the machines, and the folds of categories by their names.
pub(super) fn mend(kept: Kept, folder: &Path) -> Kept {
    let Some(choices) = choices(&folder.join(FILE)) else {
        return kept;
    };
    let whole = serde_json::to_value(&kept).unwrap_or_default();
    let mut old = Old { folder: folder.into(), choices, whole, rest: BTreeMap::new() };
    before::order(&mut old);
    list::shut(&mut old);
    serde_json::from_value(old.whole).unwrap_or(kept)
}

fn choices(file: &Path) -> Option<BTreeMap<String, String>> {
    if fs::metadata(file).ok()?.len() > LARGEST {
        return None;
    }
    let bytes = fs::read(file).ok()?;
    let copy = copy(&String::from_utf8_lossy(&bytes)).filter(|copy| copy.version == 1)?;
    let texts = copy.choices.into_iter().filter_map(|(key, value)| match value {
        Value::String(text) if text.len() <= LONGEST => Some((key, text)),
        _ => None,
    });
    Some(texts.collect())
}

/// All of it, or what comes before the place where it is cut.
fn copy(text: &str) -> Option<Copy> {
    serde_json::from_str(text).ok().or_else(|| {
        let (whole, _) = text.rsplit_once("\",\"")?;
        serde_json::from_str(&format!("{whole}\"}}}}")).ok()
    })
}

impl Old {
    fn text(&self, key: &str) -> Option<&str> {
        self.choices.get(key).map(String::as_str)
    }

    /// Null for one that is absent or that nobody can read.
    fn json(&self, key: &str) -> Value {
        self.text(key).and_then(|text| serde_json::from_str(text).ok()).unwrap_or_default()
    }

    /// Puts it where the window keeps it, unless the window has no such value.
    fn put(&mut self, at: &[&str], part: impl Into<Value>) {
        take(&mut self.whole, at, &part.into());
    }

    /// Those that are named after something, by the rest of their name.
    fn family(&self, name: &str) -> Vec<(String, String)> {
        let named = self.choices.iter().filter_map(|(key, text)| Some((key.strip_prefix(name)?, text)));
        named.map(|(of, text)| (of.into(), text.clone())).collect()
    }

    fn is_own(&self, folder: &Value) -> bool {
        folder.as_str().is_some_and(|folder| is_same(Path::new(folder), &self.folder))
    }

    /// Whether this is the computer the window is on: by its address and its folder, or by its name, its folder and its
    /// channel.
    fn is_here(&self, machine: &Value) -> bool {
        machine.get(1).map_or_else(|| is_local(machine), |folder| self.is_own(folder))
    }
}

/// Whether two names are those of one folder.
#[expect(clippy::disallowed_methods, reason = "both are written the same way, and nobody reads them")]
fn is_same(one: &Path, other: &Path) -> bool {
    one == other || one.canonicalize().is_ok_and(|one| other.canonicalize().is_ok_and(|other| one == other))
}

/// Whether the app called this computer that. The port changed each time.
pub fn is_local(machine: &Value) -> bool {
    let name = machine.as_str().unwrap_or_default();
    let host = name.split_once("://").map(|(_, rest)| rest);
    name == "local"
        || host.is_some_and(|host| ["127.0.0.1", "localhost", "[::1]"].iter().any(|own| host.starts_with(own)))
}

/// The conversation of this computer that a key names. Those of others say which machine they are on.
fn thread(key: &str) -> Option<ThreadId> {
    let id = key.parse().ok();
    id.or_else(|| match serde_json::from_str(key).ok()? {
        Value::Array(of) if of.len() == 2 && is_local(&of[0]) => of[1].as_str()?.parse().ok(),
        _ => None,
    })
}

#[cfg(test)]
mod tests;
