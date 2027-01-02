//! A worktree in an instant, where the disk copies a whole folder in one call.
//!
//! Beside the worktrees of a project lies one folder more, its seed: the files of a commit. A new worktree is a copy of
//! it, in which git then writes only what its own commit has otherwise. What is unusual, and what fails on the way, is
//! left to `git worktree add`.

mod grow;
mod index;

pub(super) use grow::{fell, forget, grow, tidy};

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
    time::Instant,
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
    /// When the unused ones were last looked for.
    tidied: Mutex<Option<Instant>>,
}

#[derive(Default, Serialize, Deserialize)]
struct Facts {
    version: u32,
    commit: String,
    /// The settings that its files were written by.
    setup: String,
}

impl Facts {
    fn of(seed: &Path) -> Result<Self> {
        Ok(serde_json::from_slice(&fs::read(seed.join(OWN).join(FACTS))?)?)
    }
}

/// A worktree as `git worktree add` is asked for it.
pub(super) struct Wanted<'a> {
    pub path: &'a str,
    pub options: &'a [&'a str],
    /// The branch or the commit it is asked for by.
    pub what: &'a str,
    /// The commit that is, as far as is known.
    pub commit: &'a str,
    /// The branch that is made with it, and the commit this starts from.
    pub new: Option<(&'a str, &'a str)>,
}

/// A copy of the seed with the files of a commit, which git knows nothing of yet. What is left of it goes with this.
pub(super) struct Hatched {
    copy: PathBuf,
    index: Vec<u8>,
}

impl Drop for Hatched {
    fn drop(&mut self) {
        let copy = std::mem::take(&mut self.copy);
        drop(spawn_blocking(move || erase(&copy)));
    }
}

/// Copies the seed for a worktree at `path`, at its commit. Nobody has to pass the gate for that. None where git has to
/// make the worktree.
pub(super) async fn hatch(git: &Git, project: &str, path: &str, commit: &str) -> Option<Hatched> {
    let seeds = Path::new(path).parent()?.join(FOLDER);
    let id = subvolume::id(&seeds.join(READY)).ok()?;
    let mut hatched = Hatched { copy: name(&seeds, "new"), index: vec![] };
    match make(git, project, commit, &seeds, &id, &hatched.copy).await {
        Ok(index) => hatched.index = index,
        Err(error) => {
            log!(Debug, "git makes the worktree {path} itself: {}", error.problem().message);
            return None;
        }
    }
    Some(hatched)
}

/// Makes the copy, and gives its index. The seed goes when it is not whole, or when git no longer has its commit.
async fn make(git: &Git, project: &str, commit: &str, seeds: &Path, id: &str, copy: &Path) -> Result<Vec<u8>> {
    let (setup, store) = tokio::join!(setup(git, project), store(git));
    let (setup, store) = (setup?, store?);
    subvolume::copy(&seeds.join(READY), copy)?;
    match fill(git, store, commit, &setup, copy).await {
        Ok(Some(index)) => Ok(index),
        Ok(None) => refuse!("the seed has other settings or attributes than {commit}"),
        Err(error) => {
            discard(seeds, id);
            Err(error)
        }
    }
}

/// None where the seed is whole, and its files are written in another way than those of this commit.
async fn fill(git: &Git, store: PathBuf, commit: &str, setup: &str, copy: &Path) -> Result<Option<Vec<u8>>> {
    // Another seed can have taken the place of the one that was there a moment ago.
    let facts = Facts::of(copy)?;
    if (facts.version, &*facts.setup) != (VERSION, setup) {
        return Ok(None);
    }
    let index = copy.join(OWN).join("index");
    let at = Git::at(copy).with_store(store).with_index(index.clone()).within(CHECKOUT);
    if facts.commit != commit {
        if !turns_into(&at, &facts, commit).await? {
            return Ok(None);
        }
        let workers = workers(git).await?;
        let turn = ["read-tree", "-m", "-u", &facts.commit, commit];
        at.run(PLAIN.iter().chain(workers).chain(&turn)).await?;
    }
    let copy = copy.to_path_buf();
    spawn_blocking(move || index::date(&copy, &index)).await?.map(Some)
}

/// Takes the seed with this id away, which nothing can be made of. It has another name before anything in it goes, so
/// whoever copies it at that moment has all of it or none.
fn discard(seeds: &Path, id: &str) {
    let (ready, gone) = (seeds.join(READY), name(seeds, "next"));
    if subvolume::id(&ready).is_ok_and(|now| now == id) && fs::rename(ready, &gone).is_ok() {
        drop(spawn_blocking(move || erase(&gone)));
    }
}

/// Whether a hook is there that does anything. Husky has one of each name, which calls the one that the project has in
/// the folder above, if any.
fn does_something(hook: &Path) -> bool {
    let calls_another = || fs::read_to_string(hook).is_ok_and(|text| text.trim_end().ends_with("/h\""));
    let has_another = || hook.ancestors().nth(2).is_none_or(|above| above.join("post-checkout").exists());
    hook.exists() && (!calls_another() || has_another())
}

impl Hatched {
    /// Has git know it as a worktree, for who passed the gate. Says no where git has to make that, and then nothing is
    /// left.
    pub async fn settle(self, git: &Git, wanted: &Wanted<'_>) -> bool {
        let path = Path::new(wanted.path);
        let Err(error) = self.register(git, wanted, path).await else { return true };
        log!(Debug, "git makes the worktree {} itself: {}", wanted.path, error.problem().message);
        // Ours is locked until all is done. Another folder there is somebody else's.
        if undo::is_part(path) {
            let _ = undo::clear(git, wanted.path).await;
        }
        // Git makes the branch before it looks at the folder, so it is there also when git refused that.
        if let Some((branch, commit)) = wanted.new {
            let _ = git.ask(["update-ref", "-d", &format!("refs/heads/{branch}"), commit]).await;
        }
        false
    }

    async fn register(&self, git: &Git, wanted: &Wanted<'_>, path: &Path) -> Result<()> {
        // Git calls a worktree that is locked for this reason one whose files are not all there, and so does a next core.
        let add = ["worktree", "add", "--quiet", "--no-checkout", "--lock", "--reason", "initializing"];
        git.run(add.iter().chain(wanted.options).chain(&["--", wanted.path, wanted.what])).await?;
        let Some(store) = undo::store(path) else { refuse!("{} has no repository", wanted.path) };
        // Somebody can have moved the branch meanwhile. The files of the old commit would take that back.
        if wanted.what != wanted.commit && Git::at(path).line(["rev-parse", "HEAD"]).await? != wanted.commit {
            refuse!("{} is no longer at {}", wanted.what, wanted.commit);
        }
        fs::write(store.join("index"), &self.index)?;
        fs::write(store.join(SAYS), subvolume::id(&self.copy)?)?;
        let own = self.copy.join(OWN);
        fs::remove_dir_all(&own)?;
        fs::copy(path.join(OWN), &own)?;
        subvolume::exchange(&self.copy, path)?;
        Ok(fs::remove_file(store.join("locked"))?)
    }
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
/// any file.
async fn turns_into(at: &Git, facts: &Facts, commit: &str) -> Result<bool> {
    let changed = at.run(["diff-tree", "-r", "-z", "--name-only", &facts.commit, commit]).await?;
    Ok(!records(&changed).any(|name| name.ends_with(b".gitattributes")) && !are_filtered(at, &changed).await?)
}

/// Whether a command of the repository or of the person writes any of these files. Only git knows how to run it.
async fn are_filtered(at: &Git, names: &[u8]) -> Result<bool> {
    let filters = at.feed(["check-attr", "--cached", "-z", "--stdin", "filter"], names).await?;
    let filters: Vec<_> = records(&filters).collect();
    Ok(filters.as_chunks().0.iter().any(|[_, _, filter]| ![&b"unspecified"[..], b"unset"].contains(filter)))
}

/// All that decides how git writes a file, as one word. An error for a repository in which git does more than that.
async fn setup(git: &Git, project: &str) -> Result<String> {
    let files = ["GIT_ATTR_SYSTEM", "GIT_ATTR_GLOBAL"].map(|name| git.ask(["var", name]));
    let [system, global] = files;
    let hook = git.line(["rev-parse", "--git-path", "hooks/post-checkout"]);
    let (all, hook, store, system, global) =
        tokio::join!(git.run(["config", "--null", "--list"]), hook, store(git), system, global);
    if does_something(&Path::new(project).join(hook?)) {
        refuse!("a hook of the person runs in every new worktree");
    }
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
        // What is copied from here on says nothing of itself, and is no seed.
        let _ = fs::remove_file(path.join(OWN).join(FACTS));
        let _ = host::remove_folder(path);
    }
}

/// Which copy a worktree is, if it is one that was made here.
pub(super) fn own(folder: &Path) -> Option<String> {
    let id = fs::read_to_string(undo::store(folder)?.join(SAYS)).ok()?;
    (subvolume::id(folder).ok()? == id).then_some(id)
}

/// Removes a worktree in one call if it is a copy that was made here. When the system does not allow that, all of it is
/// there as it was.
pub(super) fn remove(folder: &Path) -> bool {
    own(folder).is_some_and(|id| subvolume::remove(folder, &id).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    #[test]
    fn a_hook_of_husky_does_something_when_the_project_has_one() {
        let base = env::temp_dir().join(format!("boite-hooks-{}", std::process::id()));
        let all = base.join(".husky/_");
        fs::create_dir_all(&all).unwrap();
        let hook = all.join("post-checkout");
        assert!(!does_something(&hook));
        fs::write(&hook, "#!/usr/bin/env sh\n. \"$(dirname \"$0\")/h\"").unwrap();
        assert!(!does_something(&hook));
        fs::write(base.join(".husky/post-checkout"), "bun install\n").unwrap();
        assert!(does_something(&hook));
        fs::remove_file(base.join(".husky/post-checkout")).unwrap();
        fs::write(&hook, "#!/bin/sh\nbun install\n").unwrap();
        assert!(does_something(&hook));
        fs::remove_dir_all(&base).unwrap();
    }
}
