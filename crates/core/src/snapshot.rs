//! The files of a folder at some moment, as a tree in the object store of its repository.
//!
//! The person's index, branches and stash are never touched. The index here is one of ours, beside theirs: it starts as
//! a copy, so that only what changed is ever read. A folder in no repository has one that is ours altogether, and that
//! nobody sees there. No filter runs: what one converts has no copy, only [a mark](Mark) that says whether it changed.

mod endings;
mod listed;

use crate::{
    disk,
    error::{Error, Result, refuse},
    git::{Git, records},
    token,
};
use api::ThreadId;
use endings::endings;
use host::task::spawn_blocking;
use listed::listed;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    env,
    io::ErrorKind,
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};
use tokio::{fs, join, try_join};

/// A prompt waits for its copy this long at most, and as long before it for what others still do there.
pub const PATIENCE: Duration = Duration::from_secs(10);
/// A file larger than this is not kept.
pub const LARGE: u64 = 16 << 20;
/// More than this at once is no work of a person or an agent: something that should be ignored is not.
const MOST_FILES: usize = 20_000;
const MOST_BYTES: u64 = 256 << 20;
/// How a client knows that a file is not what somebody wants to change any more.
pub const CONFLICT: &str = "file-conflict";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub tree: String,
    /// Files that are not as git has them and have no copy, for they are too large or a filter converts them.
    pub large: BTreeMap<String, Mark>,
    /// Of the files that changed since the one before: those that had other [line endings](endings) until then.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub endings: BTreeSet<String>,
}

/// The size of a file, and when it was written, in milliseconds.
pub type Mark = (u64, u64);

/// How one file goes from a state to another.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub path: Vec<u8>,
    pub from: Entry,
    pub to: Entry,
    /// Whether git ends its lines as it writes the file, or gives it back to the byte.
    pub endings: bool,
}

/// A file as a tree has it. Its mode is all zeros where there is none.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    mode: String,
    id: String,
}

impl Entry {
    pub fn is_there(&self) -> bool {
        self.mode != "000000"
    }
}

/// How to give files back what a change took from them.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Undo {
    pub root: PathBuf,
    pub store: PathBuf,
    /// The files as the change left them, as a tree, and as it had found them.
    from: String,
    to: String,
    /// Those that had other line endings.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    endings: BTreeSet<String>,
    /// How many it changed.
    pub count: usize,
}

/// A folder of a repository, with an index of ours.
pub struct Repository {
    pub root: PathBuf,
    /// Where git keeps what it knows of it.
    pub store: PathBuf,
    git: Git,
    /// From the top of the repository to the folder, with a slash at the end.
    prefix: String,
    /// Whether git has filters, so some files may have no copy.
    has_filters: bool,
    /// Whether nobody else uses it, so nobody else cleans it.
    ours: bool,
}

/// Refuses to keep copies of a folder that has more in it than the work of anybody, which git may say of one `in_git`.
pub fn refuse_vast(folder: &Path, copies: &Path, in_git: bool) -> Result<()> {
    // Each copy would hold those before it, and the journal would go back with the files.
    let is_around_us = copies.starts_with(folder);
    let is_vast = || folder.parent().is_none() || env::home_dir().is_none_or(|home| home.starts_with(folder));
    if is_around_us || !in_git && is_vast() {
        refuse!(
            { "says": "files-vast", "folder": folder.display().to_string() },
            "{} holds too much to keep a copy.",
            folder.display()
        );
    }
    Ok(())
}

/// All but [`open`](Self::open) is for who has the store [to itself](crate::App::repositories).
impl Repository {
    pub async fn open(folder: &Path) -> Result<Self> {
        let git = Git::at(folder);
        let known = git.run(["rev-parse", "--absolute-git-dir", "--show-prefix"]);
        let (known, git) = try_join!(known, git.clone().within(PATIENCE).unfiltered())?;
        let known = String::from_utf8_lossy(&known).replace('\r', "");
        // A name may begin or end with a space.
        let (store, prefix) = known.split_once('\n').unwrap_or_default();
        Self::with_index(git, folder.into(), store.into(), prefix.trim_end_matches('\n').into(), false).await
    }

    /// One of ours, kept in `copies`, for a folder that is in none.
    pub async fn own(folder: &Path, copies: &Path) -> Result<Self> {
        refuse_vast(folder, copies, false)?;
        let store = copies.join(token::hash(&*folder.to_string_lossy()));
        let git = Git::at(folder).with_store(store.clone());
        if !fs::try_exists(store.join("HEAD")).await? {
            drop_store(&store).await;
            fs::create_dir_all(&store).await?;
            git.run(["init", "--quiet", "--template="]).await?;
            // Every file comes back as it was, whatever the person has git do to line endings.
            git.run(["config", "core.autocrlf", "false"]).await?;
            // The person has not said what is no work of anybody, and secrets are not copied.
            fs::create_dir_all(store.join("info")).await?;
            fs::write(store.join("info").join("exclude"), "node_modules\n.boite\n.env*\n").await?;
        }
        let git = git.within(PATIENCE).unfiltered().await?;
        Self::with_index(git, folder.into(), store, String::new(), true).await
    }

    async fn with_index(
        (git, has_filters): (Git, bool),
        root: PathBuf,
        store: PathBuf,
        prefix: String,
        ours: bool,
    ) -> Result<Self> {
        let index = store.join("boite").join("index");
        let is_new = !fs::try_exists(&index).await?;
        if is_new {
            fs::create_dir_all(store.join("boite")).await?;
            // One without any commit or file has none.
            let _ = fs::copy(store.join("index"), &index).await;
        }
        let git = git.with_index(index);
        if is_new && !ours {
            // The person may have git look away from a file: it changes all the same.
            let listed = git.run(["ls-files", "-v", "-z"]).await?;
            let hidden = records(&listed).filter(|record| record[0].is_ascii_lowercase());
            let hidden = hidden.flat_map(|record| [&record[2..], b"\0"].concat()).collect::<Vec<_>>();
            if !hidden.is_empty() {
                git.feed(["update-index", "--no-assume-unchanged", "-z", "--stdin"], &hidden).await?;
            }
        }
        Ok(Self { git, root, store, prefix, has_filters, ours })
    }

    /// Git as the person has it in this folder, which finds the trees from here too.
    pub fn theirs(&self) -> Git {
        let git = Git::at(&self.root).within(PATIENCE);
        if self.ours { git.with_objects(self.store.join("objects")) } else { git }
    }

    pub async fn snapshot(&self) -> Result<Snapshot> {
        // Left by a git that was killed.
        let _ = fs::remove_file(self.store.join("boite").join("index.lock")).await;
        // Most often nothing changed since the last one, and this is the tree already. A list of ours may write to the
        // index, which one git does at a time.
        let (changed, same) = if self.ours {
            (listed(&self.git, true).await, None)
        } else {
            let (changed, same) = join!(listed(&self.git, false), self.git.line(["write-tree"]));
            (changed, Some(same))
        };
        let changed = changed?;
        let converted = self.converted(&changed).await?;
        let (mut folders, mut files, mut large, mut bytes) = (vec![], vec![], BTreeMap::new(), 0);
        // A name with a slash at the end is another repository.
        for (count, path) in records(&changed).filter(|path| !path.ends_with(b"/")).enumerate() {
            let mut input = &mut files;
            if let Ok(found) = fs::symlink_metadata(self.root.join(host::path_of(path))).await {
                if found.is_dir() {
                    // It was a file, which git takes out only before it hears of what is in the folder.
                    input = &mut folders;
                } else if found.len() > LARGE || converted.contains(path) {
                    let written = found.modified().ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok());
                    let written = written.unwrap_or_default().as_millis() as u64;
                    large.insert(String::from_utf8_lossy(path).into(), (found.len(), written));
                    continue;
                } else {
                    bytes += found.len();
                }
            }
            if count == MOST_FILES || bytes > MOST_BYTES {
                refuse!(
                    { "says": "files-flood", "folder": self.root.display().to_string() },
                    "Too much changed at once in {} to keep a copy.",
                    self.root.display()
                );
            }
            input.extend_from_slice(path);
            input.push(0);
        }
        let input = [folders, files].concat();
        if let (true, Some(same)) = (input.is_empty(), same) {
            return Ok(Snapshot { tree: same?, large, endings: BTreeSet::new() });
        }
        let endings = endings(&self.git, &input).await?;
        self.git.feed(["update-index", "--add", "--remove", "--replace", "-z", "--stdin"], &input).await?;
        Ok(Snapshot { tree: self.git.line(["write-tree"]).await?, large, endings })
    }

    /// The tree of all files as our index has them, but for some: `lay` puts these as they were into the folder it is
    /// given. It says which are there, then which were not. With it come those that have other line endings in git.
    pub async fn tree_of(
        &self,
        lay: impl FnOnce(&Path) -> Result<[Vec<String>; 2]> + Send + 'static,
    ) -> Result<(String, BTreeSet<String>)> {
        let ours = self.store.join("boite");
        let was = ours.join("was");
        let (top, index) = (was.join("files"), was.join("index"));
        // Left by a core that ended meanwhile.
        let _ = fs::remove_dir_all(&was).await;
        let folder = top.join(host::path_of(self.prefix.as_bytes()));
        fs::create_dir_all(&folder).await?;
        // One without any file has none.
        let _ = fs::copy(ours.join("index"), &index).await;
        let [there, gone] = spawn_blocking(move || lay(&folder)).await??;
        let git = self.git.clone().with_store(self.store.clone()).with_index(index).over(top);
        let named =
            |names: Vec<String>| names.iter().map(|name| format!("{}{name}\0", self.prefix)).collect::<String>();
        git.feed(["update-index", "--force-remove", "-z", "--stdin"], named(gone).as_bytes()).await?;
        let there = named(there);
        git.feed(["update-index", "--add", "--replace", "-z", "--stdin"], there.as_bytes()).await?;
        let tree = git.line(["write-tree"]).await?;
        let endings = endings(&git, there.as_bytes()).await?;
        let _ = fs::remove_dir_all(was).await;
        Ok((tree, endings.iter().filter_map(|name| name.strip_prefix(&self.prefix)).map(Into::into).collect()))
    }

    /// Which of some files, listed with `-z`, git converts by a filter.
    pub async fn converted(&self, files: &[u8]) -> Result<HashSet<Vec<u8>>> {
        if !self.has_filters || files.is_empty() {
            return Ok(HashSet::new());
        }
        let known = self.git.feed(["check-attr", "-z", "--stdin", "filter"], files).await?;
        // The path, the name of the attribute, its value.
        let known: Vec<_> = records(&known).collect();
        let known = known.as_chunks().0.iter().filter(|[_, _, value]| !matches!(*value, b"unspecified" | b"unset"));
        Ok(known.map(|[path, ..]| path.to_vec()).collect())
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

    /// What changed in the folder between two trees.
    pub async fn changes(&self, from: &str, to: &str) -> Result<Vec<Change>> {
        if from == to { Ok(vec![]) } else { changes(&self.git, from, to).await }
    }

    /// The folders inside this one that a tree has.
    pub async fn folders(&self, tree: &str) -> Result<HashSet<PathBuf>> {
        let listed = self.git.run(["ls-tree", "-r", "-d", "--name-only", "-z", tree]).await?;
        Ok(records(&listed).map(host::path_of).collect())
    }

    /// Makes changes to files that are as the tree `expected` has them, all of them or none.
    pub async fn make(&self, expected: &str, changes: &[Change]) -> Result<Undo> {
        self.make_since(expected, changes, "since then").await
    }

    async fn make_since(&self, expected: &str, changes: &[Change], when: &str) -> Result<Undo> {
        // Git copies no folder where a file it knows became a pipe.
        for Change { path, .. } in changes {
            let there = fs::symlink_metadata(self.root.join(host::path_of(path))).await;
            if there.is_ok_and(|it| !(it.is_file() || it.is_symlink() || it.is_dir())) {
                return Err(conflict(&String::from_utf8_lossy(path), when));
            }
        }
        let now = self.snapshot().await?;
        let paths: HashSet<_> = changes.iter().map(|change| &*change.path).collect();
        let since = self.changes(expected, &now.tree).await?;
        // One that became too large to have a copy is in no tree.
        let mut since = since.iter().map(|other| &*other.path).chain(now.large.keys().map(|name| name.as_bytes()));
        if let Some(path) = since.find(|path| paths.contains(path)) {
            return Err(conflict(&String::from_utf8_lossy(path), when));
        }
        let names = changes.iter().flat_map(|change| [&*change.path, b"\0"].concat()).collect::<Vec<_>>();
        let endings = endings(&self.git, &names).await?;
        let written = self.write(changes).await;
        let then = self.snapshot().await?;
        let (root, store, count) = (self.root.clone(), self.store.clone(), changes.len());
        let undo = Undo { root, store, from: then.tree, to: now.tree, endings, count };
        if let Err(error) = written {
            self.write(&self.taken(&undo).await?).await?;
            return Err(error);
        }
        Ok(undo)
    }

    /// Takes a change back, if the files are still as it left them. That is a change too.
    pub async fn undo(&self, undo: &Undo) -> Result<Undo> {
        self.make_since(&undo.from, &self.taken(undo).await?, "since the undo").await
    }

    async fn taken(&self, undo: &Undo) -> Result<Vec<Change>> {
        let mut changes = self.changes(&undo.from, &undo.to).await?;
        for change in &mut changes {
            change.endings = undo.endings.contains(&*String::from_utf8_lossy(&change.path));
        }
        Ok(changes)
    }

    async fn write(&self, changes: &[Change]) -> Result<()> {
        let (mut index, mut written, mut gone) = (vec![], [vec![], vec![]], vec![]);
        // What goes comes first: a file can take the place of a folder.
        let (there, away): (Vec<_>, Vec<_>) = changes.iter().partition(|change| change.to.is_there());
        for Change { path, to, endings, .. } in away.into_iter().chain(there) {
            index.extend_from_slice(format!("{} {}\t{}", to.mode, to.id, self.prefix).as_bytes());
            index.extend_from_slice(path);
            index.push(0);
            if to.is_there() {
                let written = &mut written[usize::from(*endings)];
                written.extend_from_slice(path);
                written.push(0);
            } else {
                gone.push(self.root.join(host::path_of(path)));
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
        let files = written.iter().flat_map(|written| records(written));
        let files: Vec<_> = files.map(|path| self.root.join(host::path_of(path))).collect();
        let rights: Vec<_> = files.iter().map(|file| disk::Rights::of(file)).collect();
        let Some(id) = changes.first().map(|change| &change.to.id) else { return Ok(()) };
        for (git, written) in [self.git.clone().verbatim(id), self.git.clone()].iter().zip(&written) {
            if !written.is_empty() {
                // With the size of each file, which says how its lines end.
                git.feed(["checkout-index", "--index", "--force", "-z", "--stdin"], written).await?;
            }
        }
        for (file, rights) in files.iter().zip(rights) {
            rights.give(file)?;
        }
        Ok(())
    }
}

/// What changed between two trees, or commits, in the folder git is in.
pub async fn changes(git: &Git, from: &str, to: &str) -> Result<Vec<Change>> {
    let compare = ["diff-tree", "-r", "--raw", "--no-renames", "--no-abbrev", "--relative", "-z", from, to];
    let output = git.run(compare).await?;
    let mut records = records(&output);
    let mut changes = vec![];
    // `:mode mode id id letter`, then the path.
    while let (Some(what), Some(path)) = (records.next(), records.next()) {
        let what = String::from_utf8_lossy(what);
        let [before, after, old, new, _] = what[1..].split(' ').collect::<Vec<_>>()[..] else { continue };
        // A repository inside this one is not ours to move.
        if ![before, after].contains(&"160000") {
            let entry = |mode: &str, id: &str| Entry { mode: mode.into(), id: id.into() };
            changes.push(Change { path: path.into(), from: entry(before, old), to: entry(after, new), endings: true });
        }
    }
    Ok(changes)
}

/// A file somebody else changed meanwhile: nothing is written.
pub fn conflict(path: &str, when: &str) -> Error {
    let message = format!("{path} changed {when}: taking the files back would lose that.");
    Error::Because(message, json!({ "field": "path", "path": path, "reason": CONFLICT }))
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
