//! A worktree in an instant, where the disk copies a whole folder in one call.
//!
//! Beside the worktrees of a project lies one folder more, its seed: the files of a commit, and the packages they ask
//! for if a folder of the project had them. A new worktree is a copy of it, in which git then writes only what its own
//! commit has otherwise. What is unusual, and what fails on the way, is left to `git worktree add`.

mod grow;
mod index;
mod packages;

pub(super) use grow::{forget, grow, tidy};

use super::{CHECKOUT, make::random, undo};
use crate::{
    error::{Result, log, refuse},
    git::{Git, records},
};
use api::Time;
use host::{subvolume, task::spawn_blocking};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

/// The folder of the seed, beside the worktrees, and what the seed is called there.
const FOLDER: &str = ".boite-seed";
const READY: &str = "ready";
/// Where a repository would be, a seed has its index and what it says of itself: a copy takes both along.
const OWN: &str = ".git";
const FACTS: &str = "seed.json";
/// Another number for seeds that are made in another way.
const VERSION: u32 = 1;
/// The file where git keeps what it knows of a worktree that says which copy this one is.
const SAYS: &str = "boite-snapshot";
/// The index is one file of the simplest kind, and a folder of another repository is left alone.
const PLAIN: [&str; 8] = [
    "-c",
    "index.version=2",
    "-c",
    "core.splitIndex=false",
    "-c",
    "core.untrackedCache=false",
    "-c",
    "submodule.recurse=false",
];

#[derive(Default)]
pub(super) struct State {
    /// The folders of worktrees whose disk has no such copies.
    without: Mutex<HashSet<PathBuf>>,
    /// Those that get a seed in a moment.
    waiting: Mutex<HashSet<PathBuf>>,
    growing: tokio::sync::Mutex<()>,
}

#[derive(Default, Serialize, Deserialize)]
struct Facts {
    version: u32,
    commit: String,
    /// The settings that its files were written by.
    setup: String,
    /// The folders of its packages, and the lockfiles that name these.
    packages: Vec<String>,
    locks: Vec<String>,
}

impl Facts {
    fn of(seed: &Path) -> Result<Self> {
        Ok(serde_json::from_slice(&fs::read(seed.join(OWN).join(FACTS))?)?)
    }
}

/// A worktree as `git worktree add` is asked for it.
pub(super) struct Wanted<'a> {
    pub project: &'a str,
    pub path: &'a str,
    pub options: &'a [&'a str],
    /// The branch or the commit it is asked for by, and that commit.
    pub what: &'a str,
    pub commit: &'a str,
    /// The branch that is made with it.
    pub new: Option<&'a str>,
}

/// Makes a worktree from the seed, for who passed the gate. Says no where git has to make it, and then nothing is left.
pub(super) async fn add(git: &Git, wanted: &Wanted<'_>) -> bool {
    let path = Path::new(wanted.path);
    let Some(seeds) = path.parent().map(|root| root.join(FOLDER)).filter(|seeds| seeds.join(READY).is_dir()) else {
        return false;
    };
    let copy = name(&seeds, "new");
    let Err(error) = hatch(git, wanted, &seeds.join(READY), &copy).await else { return true };
    log!(Debug, "git makes the worktree {} itself: {}", wanted.path, error.problem().message);
    let _ = spawn_blocking(move || erase(&copy)).await;
    if path.symlink_metadata().is_ok() {
        let _ = undo::clear(git, wanted.path).await;
        if let Some(branch) = wanted.new {
            let _ = git.ask(["update-ref", "-d", &format!("refs/heads/{branch}"), wanted.commit]).await;
        }
    }
    false
}

async fn hatch(git: &Git, wanted: &Wanted<'_>, seed: &Path, copy: &Path) -> Result<()> {
    let (path, project) = (Path::new(wanted.path), Path::new(wanted.project));
    let hook = ["rev-parse", "--git-path", "hooks/post-checkout"];
    let (hook, setup, store) = tokio::join!(git.line(hook), setup(git), store(git));
    let (hook, setup, store) = (hook?, setup?, store?);
    let refuse_hook = |folder: &Path| {
        if folder.join(&hook).exists() {
            refuse!("a hook of the person runs in every new worktree");
        }
        Ok(())
    };
    refuse_hook(project)?;
    subvolume::copy(seed, copy)?;
    // Another seed can have taken the place of the one that was there a moment ago.
    let facts = Facts::of(copy)?;
    if (facts.version, &facts.setup) != (VERSION, &setup) {
        refuse!("the seed was made by other settings");
    }
    let own = copy.join(OWN);
    let at = Git::at(copy).with_store(store).with_index(own.join("index")).within(CHECKOUT);
    if facts.commit != wanted.commit {
        if !turns_into(&at, &facts, wanted.commit).await? {
            refuse!("the seed is too far from {}", wanted.commit);
        }
        let workers = workers(git).await?;
        let turn = ["read-tree", "-m", "-u", &facts.commit, wanted.commit];
        at.run(PLAIN.iter().chain(workers).chain(&turn)).await?;
    }
    if !packages::are_ignored(&at, &facts.packages).await? {
        refuse!("git would show the packages of the seed");
    }
    refuse_hook(copy)?;
    let index = {
        let copy = copy.to_path_buf();
        spawn_blocking(move || index::date(&copy, &copy.join(OWN).join("index"))).await??
    };

    // Git calls a worktree that is locked for this reason one whose files are not all there, and so does a next core.
    let add = ["worktree", "add", "--quiet", "--no-checkout", "--lock", "--reason", "initializing"];
    git.run(add.iter().chain(wanted.options).chain(&["--", wanted.path, wanted.what])).await?;
    let Some(store) = undo::store(path) else { refuse!("{} has no repository", wanted.path) };
    fs::write(store.join("index"), index)?;
    fs::write(store.join(SAYS), subvolume::id(copy)?)?;
    fs::remove_dir_all(&own)?;
    fs::copy(path.join(OWN), &own)?;
    subvolume::exchange(copy, path)?;
    fs::remove_file(store.join("locked"))?;
    // The folder that git made for it. One that stays goes with the next look at the seeds.
    let _ = fs::remove_dir_all(copy);
    Ok(())
}

/// The options that have git write as many files at once as the machine has cores, unless the person chose.
pub(super) async fn workers(git: &Git) -> Result<&'static [&'static str]> {
    let is_chosen = git.ask(["config", "--get", "checkout.workers"]).await?.is_some();
    Ok(if is_chosen { &[] } else { &["-c", "checkout.workers=0"] })
}

/// The repository that all the worktrees of it share.
async fn store(git: &Git) -> Result<PathBuf> {
    Ok(git.line(["rev-parse", "--path-format=absolute", "--git-common-dir"]).await?.into())
}

/// Whether git makes the files of a commit of those of a seed by writing only what differs. Other attributes can change
/// any file, and another lockfile asks for other packages.
async fn turns_into(at: &Git, facts: &Facts, commit: &str) -> Result<bool> {
    let changed = at.run(["diff-tree", "-r", "-z", "--name-only", &facts.commit, commit]).await?;
    let is_apart =
        |name: &[u8]| name.ends_with(b".gitattributes") || facts.locks.iter().any(|lock| lock.as_bytes() == name);
    Ok(!records(&changed).any(is_apart) && !are_filtered(at, &changed).await?)
}

/// Whether a command of the repository or of the person writes any of these files. Only git knows how to run it.
async fn are_filtered(at: &Git, names: &[u8]) -> Result<bool> {
    let filters = at.feed(["check-attr", "--cached", "-z", "--stdin", "filter"], names).await?;
    let filters: Vec<_> = records(&filters).collect();
    Ok(filters.as_chunks().0.iter().any(|[_, _, filter]| ![&b"unspecified"[..], b"unset"].contains(filter)))
}

/// All that decides how git writes a file, as one word. An error for a repository in which git does more than that.
async fn setup(git: &Git) -> Result<String> {
    let files = ["GIT_ATTR_SYSTEM", "GIT_ATTR_GLOBAL"].map(|name| git.ask(["var", name]));
    let [system, global] = files;
    let (all, store, system, global) =
        tokio::join!(git.run(["config", "--null", "--list"]), store(git), system, global);
    let mut sum = Sha256::new();
    for record in records(&all?) {
        let text = String::from_utf8_lossy(record);
        let (name, value) = text.split_once('\n').unwrap_or((&text, "true"));
        let is_on = !["false", "no", "off", "0", ""].contains(&&*value.to_lowercase());
        let is_odd = match name {
            "core.worktree" | "extensions.partialclone" => true,
            "core.sparsecheckout" | "extensions.worktreeconfig" => is_on,
            "extensions.objectformat" => value != "sha1",
            _ => name.starts_with("hook.") || name.starts_with("remote.") && name.ends_with(".promisor") && is_on,
        };
        if is_odd {
            refuse!("{name} is set");
        }
        if name.starts_with("core.") || name.starts_with("attr.") {
            sum.update(record);
            sum.update([0]);
        }
    }
    let files = [system?, global?].map(|file| file.map(PathBuf::from));
    for file in files.into_iter().chain([Some(store?.join("info/attributes"))]) {
        let text = file.and_then(|file| fs::read(file).ok()).unwrap_or_default();
        sum.update((text.len() as u64).to_le_bytes());
        sum.update(text);
    }
    Ok(sum.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

/// A name that says since when something is on its way.
fn name(seeds: &Path, kind: &str) -> PathBuf {
    seeds.join(format!("{kind}-{}-{}", Time::now().0, random()))
}

/// Removes a folder of ours, in one call where the system allows it.
fn erase(path: &Path) {
    if subvolume::id(path).and_then(|id| subvolume::remove(path, &id)).is_err() {
        let _ = subvolume::freeze(path, false);
        let _ = host::remove_folder(path);
    }
}

/// Which copy a worktree is, if it is one that was made here.
fn own(folder: &Path) -> Option<String> {
    let id = fs::read_to_string(undo::store(folder)?.join(SAYS)).ok()?;
    (subvolume::id(folder).ok()? == id).then_some(id)
}

/// Lets everybody write again in a worktree that a core was about to remove.
pub(super) fn thaw(folder: &Path) {
    if own(folder).is_some() {
        let _ = subvolume::freeze(folder, false);
    }
}

/// A worktree that is a copy made here, in which nobody writes for as long as this is there.
pub(super) struct Still {
    folder: PathBuf,
    id: String,
}

impl Still {
    pub fn of(folder: &Path) -> Option<Self> {
        let still = Self { id: own(folder)?, folder: folder.into() };
        subvolume::freeze(folder, true).is_ok().then_some(still)
    }

    /// Removes it in one call. When the system does not allow that, all of it is there as it was.
    pub fn remove(self) -> bool {
        subvolume::remove(&self.folder, &self.id).is_ok()
    }
}

impl Drop for Still {
    fn drop(&mut self) {
        let _ = subvolume::freeze(&self.folder, false);
    }
}
