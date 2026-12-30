//! What cannot be placed before the core answers, or that this window has no place for. It waits in a file of its own, each
//! under the name the app had for it and as the app stored it.

use super::Old;
use crate::{disk, kept::Nickname};
use api::{ProjectId, core::CoreInfo};
use serde_json::{Map, Value};
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
};

const FILE: &str = "window-carried.json";
const NEW: &str = "window-carried.new.json";
pub(super) const BOXES: &str = "boite.unsent.v1:";
/// What is behind the window. It waited there before the window could wear one, and has its place since.
pub const GLASS: &str = "boite.glass";
/// Placed without the core by now. A window before this one left it here.
const FOLDS: &str = "boite.categoryFolds.v1";
pub(super) const LATER: &str = "boite.updates-later";
pub const DISMISSED: &str = "boite.app-update-dismissed";
pub const PRESENCE: &str = "boite.discord-presence";
pub const STARS: &str = "boite.model-favorites.v2";
pub const OLD_STARS: &str = "boite.model-favorites.v1";
pub(super) const ARCHIVES: &str = "boite.pendingArchive.v1:";
const LATEST: &str = "boite.lastProject.v1:";
pub(super) const FOLDED: &str = "boite.foldedProjects.v1:";
pub(super) const SHELLS: &str = "boite:terminal-layout:";
pub(super) const PANELS: &str = "boite:right-panel:v1";
pub(super) const STASH: &str = "boite:composer-stash:v1";
pub(super) const VIEW: &str = "boite.project-view.v1";
const NAMES: &str = "boite.machine-profiles";
/// Those of nobody: the name of this computer, in the languages and the versions of the app.
const UNNAMED: [&str; 5] = ["This computer", "Cet ordinateur", "This PC", "Ce PC", "My computer"];

/// All that is left as it is.
const WHOLE: [&str; 14] = [
    LATER,
    DISMISSED,
    STARS,
    OLD_STARS,
    NAMES,
    "boite.envs",
    "boite.core",
    "boite.agentMoves",
    "boite.plugin-update-dismissed",
    "boite.recording-codec",
    "boite.recording-frame-rate",
    "boite.contacts-rail-folded",
    "boite.appId",
    "boite:agent-desk-seen",
];

pub(super) fn take(old: &mut Old) {
    for key in WHOLE {
        if let Some(text) = old.text(key).map(str::to_string) {
            old.rest.insert(key.into(), text);
        }
    }
    let on = old.json("boite.experiments");
    if on.as_array().is_some_and(|on| on.iter().any(|one| one == "discord-presence")) {
        old.rest.insert(PRESENCE.into(), true.to_string());
    }
    for name in [BOXES, ARCHIVES, LATEST] {
        old.rest.extend(old.family(name).into_iter().map(|(of, text)| (format!("{name}{of}"), text)));
    }
    others(old);
}

/// What the other machines have in the choices that are named after a conversation or a project.
fn others(old: &mut Old) {
    for (of, text) in old.family(FOLDED) {
        let machine: Value = serde_json::from_str(&of).unwrap_or_default();
        if !(super::is_local(&machine[0]) && old.is_own(&machine[2])) {
            old.rest.insert(format!("{FOLDED}{of}"), text);
        }
    }
    for (of, text) in old.family(SHELLS) {
        if of.ends_with(']') {
            old.rest.insert(format!("{SHELLS}{of}"), text);
        }
    }
    let mut panels = old.json(PANELS);
    if let Some(threads) = panels["threads"].as_object_mut()
        && keep_others(threads)
    {
        let all = std::mem::take(threads);
        let text = serde_json::json!({ "version": 1, "threads": all }).to_string();
        old.rest.insert(PANELS.into(), text);
    }
    let mut aside = old.json(STASH);
    if aside.as_object_mut().is_some_and(keep_others) {
        old.rest.insert(STASH.into(), aside.to_string());
    }
    let view = old.json(VIEW);
    let keys = view["keys"].as_array().into_iter().flatten().chain([&view["filter"]]);
    let mut machines = keys.filter_map(|key| serde_json::from_str::<Value>(key.as_str()?).ok());
    if machines.any(|key| !old.is_here(&key[0])) {
        old.rest.insert(VIEW.into(), view.to_string());
    }
}

/// Takes away those of this computer. Says whether any is left.
fn keep_others(threads: &mut Map<String, Value>) -> bool {
    threads.retain(|key, _| key.starts_with('[') && super::thread(key).is_none());
    !threads.is_empty()
}

/// What waits.
#[derive(Default)]
pub struct Carried {
    folder: PathBuf,
    pub(super) rest: BTreeMap<String, String>,
    /// The core said all that it has written and not sent.
    pub has_boxes: bool,
    /// How long it was when it was last the same as the file.
    written: usize,
}

impl Carried {
    pub fn read(folder: &Path) -> Self {
        let rest = disk::read(folder.join(FILE)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
        let mut new = Self { folder: folder.into(), rest: rest.unwrap_or_default(), ..Self::default() };
        new.written = new.len();
        new.rest.remove(FOLDS);
        new
    }

    /// Without this file what waits is lost, and the rest is not.
    pub(super) fn leave(folder: &Path, rest: BTreeMap<String, String>) {
        if !rest.is_empty() {
            let _ = Self { folder: folder.into(), rest, ..Self::default() }.write();
        }
    }

    /// How long all of it is, which changes with each part that is placed.
    fn len(&self) -> usize {
        self.rest.values().map(String::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.rest.is_empty()
    }

    /// Whether something was placed that the next opening would place again.
    pub fn is_placed(&self) -> bool {
        self.len() != self.written
    }

    /// Takes one out, to put it in its place.
    pub fn take(&mut self, key: &str) -> Option<String> {
        self.rest.remove(key)
    }

    pub(super) fn is_own(&self, folder: &Value) -> bool {
        folder.as_str().is_some_and(|folder| super::is_same(Path::new(folder), &self.folder))
    }

    /// The projects of this computer that were put away, or brought back, while its core was not there.
    pub fn archives(&mut self) -> Vec<(String, bool)> {
        self.archives_of(|carried, of| super::is_local(&of[0]) && carried.is_own(&of[1]))
    }

    /// The same of the machine that has this address and this folder.
    pub(super) fn archives_of(&mut self, is_it: impl Fn(&Self, &Value) -> bool) -> Vec<(String, bool)> {
        let own = self.family(ARCHIVES, |of| serde_json::from_str(of).is_ok_and(|of| is_it(self, &of)));
        let all = own.iter().filter_map(|key| serde_json::from_str::<Map<String, Value>>(&self.take(key)?).ok());
        all.flatten().filter_map(|(id, away)| Some((id, away.as_bool()?))).collect()
    }

    /// The project of this computer that the person was in last.
    pub fn latest(&mut self) -> Option<ProjectId> {
        self.latest_of(|carried, of| super::is_local(&of[0]) && carried.is_own(&of[1]))
    }

    /// The same of the machine that has this address.
    pub(super) fn latest_of(&mut self, is_it: impl Fn(&Self, &Value) -> bool) -> Option<ProjectId> {
        let own = self.family(LATEST, |of| serde_json::from_str(of).is_ok_and(|of| is_it(self, &of)));
        own.iter().filter_map(|key| self.take(key)?.parse().ok()).next_back()
    }

    /// The name and the sign a person gave the machine of this core, if they did.
    pub fn named(&mut self, core: &CoreInfo) -> Option<Nickname> {
        let mut all: Map<String, Value> = serde_json::from_str(self.rest.get(NAMES)?).ok()?;
        let key = serde_json::to_string(&(&core.hostname, &core.data_dir, &core.channel)).ok()?;
        let one = all.remove(&key)?;
        if all.is_empty() {
            self.rest.remove(NAMES);
        } else {
            self.rest.insert(NAMES.into(), Value::Object(all).to_string());
        }
        let label = one["label"].as_str().unwrap_or_default().trim();
        let is_given = one["named"] != false && label != core.hostname && !UNNAMED.contains(&label);
        let name = if is_given { label } else { "" };
        let icon = one["icon"].as_str().unwrap_or_default();
        Some(Nickname { name: name.into(), icon: icon.into() })
    }

    /// All of it or nothing, whatever happens meanwhile. With nothing left there is no file.
    pub fn write(&mut self) -> io::Result<()> {
        self.written = self.len();
        let file = self.folder.join(FILE);
        if self.rest.is_empty() {
            return disk::remove_file(file);
        }
        let new = self.folder.join(NEW);
        disk::write(&new, serde_json::to_vec(&self.rest)?)?;
        disk::rename(new, file)
    }
}
