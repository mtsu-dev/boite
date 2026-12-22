//! The files of a repository at some moment, as a tree in its own object store.
//!
//! The person's index, branches and stash are never touched. The index here is one of ours, beside theirs: it starts as
//! a copy, so that only what changed is ever read. A folder in no repository has one that is ours altogether, and that
//! nobody sees there.

use crate::{
    error::{Result, refuse},
    git::{Git, records},
    token,
};
use api::ThreadId;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    env,
    io::ErrorKind,
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};
use tokio::{fs, try_join};

/// A prompt waits for its copy this long at most.
pub const PATIENCE: Duration = Duration::from_secs(10);
/// A file larger than this is not kept.
const LARGE: u64 = 16 << 20;
/// More than this at once is no work of a person or an agent: something that should be ignored is not.
const MOST_FILES: usize = 20_000;
const MOST_BYTES: u64 = 256 << 20;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub tree: String,
    /// The commit that was checked out.
    pub head: Option<String>,
    /// Files too large to keep that are not as git has them: their size, and when they were written, in milliseconds.
    pub large: BTreeMap<String, (u64, u64)>,
}

/// How one file goes from a state to another.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub path: Vec<u8>,
    pub from: Entry,
    pub to: Entry,
}

/// A file as a tree has it. Its mode is all zeros where there is none.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    mode: String,
    id: String,
}

/// How to give files back what a change took from them.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Undo {
    pub root: PathBuf,
    /// The files as the change left them, as a tree, and as it had found them.
    from: String,
    to: String,
    /// How many it changed.
    pub count: usize,
}

/// A repository, with an index of ours.
pub struct Repository {
    pub root: PathBuf,
    /// Where git keeps what it knows of it.
    pub store: PathBuf,
    git: Git,
    /// Whether nobody else uses it, so nobody else cleans it.
    ours: bool,
}

/// All but [`open`](Self::open) is for who has the repository [to itself](crate::App::repositories).
impl Repository {
    pub async fn open(cwd: &Path) -> Result<Self> {
        let git = Git::at(cwd);
        let (root, store) =
            try_join!(git.line(["rev-parse", "--show-toplevel"]), git.line(["rev-parse", "--absolute-git-dir"]))?;
        Self::with_index(Git::at(&root), root.into(), store.into(), false).await
    }

    /// One of ours, kept in `copies`, for a folder that is in none.
    pub async fn own(folder: &Path, copies: &Path) -> Result<Self> {
        // Each copy would hold those before it, and the journal would go back with the files.
        let is_around_us = copies.starts_with(folder);
        if is_around_us || folder.parent().is_none() || env::home_dir().is_none_or(|home| home.starts_with(folder)) {
            refuse!("{} holds too much to keep a copy.", folder.display());
        }
        let store = copies.join(token::hash(&*folder.to_string_lossy()));
        let git = Git::at(folder).with_store(store.clone());
        if !fs::try_exists(store.join("HEAD")).await? {
            drop_store(&store).await;
            fs::create_dir_all(&store).await?;
            git.run(["init", "--quiet", "--template="]).await?;
            // Every file comes back as it was, whatever the person has git do to line endings.
            git.run(["config", "core.autocrlf", "false"]).await?;
        }
        Self::with_index(git, folder.into(), store, true).await
    }

    async fn with_index(git: Git, root: PathBuf, store: PathBuf, ours: bool) -> Result<Self> {
        let index = store.join("boite").join("index");
        if !fs::try_exists(&index).await? {
            fs::create_dir_all(store.join("boite")).await?;
            // One without any commit or file has none.
            let _ = fs::copy(store.join("index"), &index).await;
        }
        Ok(Self { git: git.with_index(index).within(PATIENCE), root, store, ours })
    }

    pub async fn snapshot(&self) -> Result<Snapshot> {
        // Left by a git that was killed.
        let _ = fs::remove_file(self.store.join("boite").join("index.lock")).await;
        let changed = ["ls-files", "--modified", "--deleted", "--others", "--exclude-standard", "-z"];
        let (changed, head) =
            try_join!(self.git.run(changed), self.git.ask(["rev-parse", "--verify", "--quiet", "HEAD"]))?;
        let (mut input, mut large, mut bytes) = (vec![], BTreeMap::new(), 0);
        // A name with a slash at the end is another repository.
        for (count, path) in records(&changed).filter(|path| !path.ends_with(b"/")).enumerate() {
            if let Ok(found) = fs::symlink_metadata(self.root.join(host::path_of(path))).await {
                if found.len() > LARGE {
                    let written = found.modified().ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok());
                    let written = written.unwrap_or_default().as_millis() as u64;
                    large.insert(String::from_utf8_lossy(path).into(), (found.len(), written));
                    continue;
                }
                bytes += found.len();
            }
            if count == MOST_FILES || bytes > MOST_BYTES {
                refuse!("Too much changed at once in {} to keep a copy.", self.root.display());
            }
            input.extend_from_slice(path);
            input.push(0);
        }
        if !input.is_empty() {
            self.git.feed(["update-index", "--add", "--remove", "--replace", "-z", "--stdin"], &input).await?;
        }
        Ok(Snapshot { tree: self.git.line(["write-tree"]).await?, head, large })
    }

    /// Has a ref keep trees, and only these, from git's collection. No log shows a tree.
    pub async fn hold(&self, thread: ThreadId, trees: &[String]) -> Result<()> {
        let entries: String =
            trees.iter().enumerate().map(|(place, tree)| format!("040000 tree {tree}\t{place:04}\0")).collect();
        let all = self.git.feed(["mktree", "-z"], entries.as_bytes()).await?;
        let all = String::from_utf8_lossy(&all);
        self.git.run(["update-ref", &held(thread), all.trim()]).await?;
        if self.ours {
            self.git.run(["gc", "--auto", "--quiet"]).await?;
        }
        Ok(())
    }

    pub async fn changes(&self, from: &str, to: &str) -> Result<Vec<Change>> {
        let output = self.git.run(["diff-tree", "-r", "--raw", "--no-renames", "--no-abbrev", "-z", from, to]).await?;
        let mut records = records(&output);
        let mut changes = vec![];
        // `:mode mode id id letter`, then the path.
        while let (Some(what), Some(path)) = (records.next(), records.next()) {
            let what = String::from_utf8_lossy(what);
            let [before, after, old, new, _] = what[1..].split(' ').collect::<Vec<_>>()[..] else { continue };
            // A repository inside this one is not ours to move.
            if ![before, after].contains(&"160000") {
                let entry = |mode: &str, id: &str| Entry { mode: mode.into(), id: id.into() };
                changes.push(Change { path: path.into(), from: entry(before, old), to: entry(after, new) });
            }
        }
        Ok(changes)
    }

    /// Makes changes to files that are as the tree `expected` has them, all of them or none.
    pub async fn make(&self, expected: &str, changes: &[Change]) -> Result<Undo> {
        let now = self.snapshot().await?;
        let paths: HashSet<_> = changes.iter().map(|change| &change.path).collect();
        let since = self.changes(expected, &now.tree).await?;
        if let Some(other) = since.iter().find(|other| paths.contains(&other.path)) {
            let path = String::from_utf8_lossy(&other.path);
            refuse!("{path} changed since then: taking the files back would lose that.");
        }
        let written = self.write(changes).await;
        let then = self.snapshot().await?;
        if let Err(error) = written {
            self.write(&self.changes(&then.tree, &now.tree).await?).await?;
            return Err(error);
        }
        Ok(Undo { root: self.root.clone(), from: then.tree, to: now.tree, count: changes.len() })
    }

    /// Takes a change back, if the files are still as it left them. That is a change too.
    pub async fn undo(&self, undo: &Undo) -> Result<Undo> {
        self.make(&undo.from, &self.changes(&undo.from, &undo.to).await?).await
    }

    async fn write(&self, changes: &[Change]) -> Result<()> {
        let (mut index, mut written, mut gone) = (vec![], vec![], vec![]);
        for Change { path, to, .. } in changes {
            index.extend_from_slice(format!("{} {}\t", to.mode, to.id).as_bytes());
            index.extend_from_slice(path);
            index.push(0);
            if to.mode == "000000" {
                gone.push(self.root.join(host::path_of(path)));
            } else {
                written.extend_from_slice(path);
                written.push(0);
            }
        }
        if !index.is_empty() {
            self.git.feed(["update-index", "-z", "--index-info"], &index).await?;
        }
        for file in &gone {
            fs::remove_file(file).await.or_else(|error| match error.kind() {
                ErrorKind::NotFound => Ok(()),
                _ => Err(error),
            })?;
            // Then the folders that held nothing else.
            for folder in file.ancestors().skip(1).take_while(|folder| *folder != self.root) {
                if fs::remove_dir(folder).await.is_err() {
                    break;
                }
            }
        }
        if !written.is_empty() {
            self.git.feed(["checkout-index", "--force", "-z", "--stdin"], &written).await?;
        }
        Ok(())
    }

    /// Whether git moved the files itself between two moments: by a pull, a checkout, anything but new commits.
    pub async fn moved(&self, since: &Snapshot, until: &Snapshot) -> Result<bool> {
        let (Some(from), Some(to)) = (&since.head, &until.head) else { return Ok(since.head != until.head) };
        if from == to {
            return Ok(false);
        }
        let log = self.git.line(["log", "--walk-reflogs", "--max-count=200", "--format=%H %gs", "HEAD"]).await?;
        let mut steps = log.lines().filter_map(|line| line.split_once(' ')).skip_while(|(commit, _)| commit != to);
        Ok(!steps.by_ref().take_while(|(commit, _)| commit != from).all(|(_, what)| what.starts_with("commit")))
    }
}

/// Removes a repository of ours. One that is half gone has no `HEAD`, and is made anew.
pub async fn drop_store(store: &Path) {
    let _ = fs::remove_file(store.join("HEAD")).await;
    let _ = fs::remove_dir_all(store).await;
}

/// The ref that keeps the trees of a conversation.
pub fn held(thread: ThreadId) -> String {
    format!("refs/boite/turns/{thread}")
}
