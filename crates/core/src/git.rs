//! Git, the program. How it is run and what it prints is known here and nowhere else.
//!
//! It runs away from the person's hooks, monitors and password prompts, speaks English, and names files as bytes: a
//! name that is not UTF-8 is shown as well as it can be and breaks no list.

use crate::{
    error::{Error, Result, refuse},
    files::{self, Reader, Side},
    router::{Ctx, Routes},
    shared::Shared,
};
use api::{
    ThreadId,
    git::{Diff, DiffParams, GitChange, GitChangeStatus, GitDiff, GitStatus, Status},
    threads::ThreadParams,
};
use serde_json::json;
use std::{
    collections::{BTreeSet, HashMap},
    ffi::OsStr,
    path::{Path, PathBuf},
    process::Output,
    time::Duration,
};
use tokio::{process::Command, try_join};

/// Longer than any look at a repository on this machine should take.
const LIMIT: Duration = Duration::from_secs(30);

/// Git in one folder.
#[derive(Clone)]
pub struct Git {
    cwd: PathBuf,
    /// Where the repository is, when git would not find it from the folder.
    store: Option<PathBuf>,
    /// An index of ours, for what must not touch the person's.
    index: Option<PathBuf>,
    /// Where it finds objects besides those of the repository.
    objects: Option<PathBuf>,
    settings: Vec<String>,
    limit: Duration,
}

impl Git {
    pub fn at(cwd: impl Into<PathBuf>) -> Self {
        Self { cwd: cwd.into(), store: None, index: None, objects: None, settings: vec![], limit: LIMIT }
    }

    pub fn with_store(self, store: PathBuf) -> Self {
        Self { store: Some(store), ..self }
    }

    pub fn with_index(self, index: PathBuf) -> Self {
        Self { index: Some(index), ..self }
    }

    pub fn with_objects(self, objects: PathBuf) -> Self {
        Self { objects: Some(objects), ..self }
    }

    /// Has it convert no file, whatever the filters of the repository are: an agent can write them, and they are
    /// commands. Says whether there are any.
    pub async fn unfiltered(mut self) -> Result<(Self, bool)> {
        // One without any setting has nothing to list.
        let names = self.finish(["config", "--null", "--name-only", "--list"], &[]).await?.stdout;
        let names = records(&names).map(String::from_utf8_lossy).collect::<Vec<_>>();
        let filters: BTreeSet<_> = names.iter().filter_map(|name| filter_of(name)).collect();
        for filter in &filters {
            let none = [("clean", ""), ("smudge", ""), ("process", ""), ("required", "false")];
            self.settings.extend(none.map(|(name, value)| format!("{filter}.{name}={value}")));
        }
        let any = !filters.is_empty();
        Ok((self, any))
    }

    pub fn within(self, limit: Duration) -> Self {
        Self { limit, ..self }
    }

    /// Runs it, whatever it says.
    pub async fn finish<A: AsRef<OsStr>>(&self, args: impl IntoIterator<Item = A>, input: &[u8]) -> Result<Output> {
        let mut command = Command::new(host::git());
        command.current_dir(&self.cwd).args(["--no-optional-locks", "--literal-pathspecs"]);
        // Git reads this name on every system. Long paths are a matter of Windows only.
        for setting in ["core.hooksPath=/dev/null", "core.fsmonitor=", "core.longpaths=true"] {
            command.args(["-c", setting]);
        }
        for setting in &self.settings {
            command.args(["-c", setting]);
        }
        command.args(args);
        for (name, value) in [("LC_ALL", "C"), ("GIT_TERMINAL_PROMPT", "0"), ("GCM_INTERACTIVE", "never")] {
            command.env(name, value);
        }
        // A core started by a hook or a script of the person would work in that repository instead.
        for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_ASKPASS", "SSH_ASKPASS"] {
            command.env_remove(name);
        }
        if let Some(store) = &self.store {
            command.env("GIT_DIR", store).env("GIT_WORK_TREE", &self.cwd);
        }
        if let Some(index) = &self.index {
            command.env("GIT_INDEX_FILE", index);
        }
        if let Some(objects) = &self.objects {
            command.env("GIT_ALTERNATE_OBJECT_DIRECTORIES", objects);
        }
        Ok(host::run(command, input, self.limit).await?)
    }

    /// What it prints, or its complaint for the person.
    pub async fn feed<A: AsRef<OsStr>>(&self, args: impl IntoIterator<Item = A>, input: &[u8]) -> Result<Vec<u8>> {
        let output = self.finish(args, input).await?;
        if !output.status.success() {
            return Err(self.complaint(&output));
        }
        Ok(output.stdout)
    }

    pub async fn run<A: AsRef<OsStr>>(&self, args: impl IntoIterator<Item = A>) -> Result<Vec<u8>> {
        self.feed(args, &[]).await
    }

    /// The one line it prints.
    pub async fn line<A: AsRef<OsStr>>(&self, args: impl IntoIterator<Item = A>) -> Result<String> {
        Ok(line(&self.run(args).await?))
    }

    /// The same for a question whose answer can be no.
    pub async fn ask<A: AsRef<OsStr>>(&self, args: impl IntoIterator<Item = A>) -> Result<Option<String>> {
        let output = self.finish(args, &[]).await?;
        Ok(output.status.success().then(|| line(&output.stdout)))
    }

    pub async fn is_repository(&self) -> Result<bool> {
        Ok(self.ask(["rev-parse", "--git-dir"]).await?.is_some())
    }

    /// Whether something in it is committed nowhere.
    pub async fn is_dirty(&self) -> Result<bool> {
        Ok(!self.run(["status", "--porcelain", "-z"]).await?.is_empty())
    }

    /// The same, or something that git was told to leave out of what it says: it removes that without a word.
    pub async fn has_own_files(&self) -> Result<bool> {
        let all = ["status", "--porcelain", "-z", "--untracked-files=normal", "--ignored=matching"];
        Ok(!self.run(all).await?.is_empty())
    }

    fn complaint(&self, output: &Output) -> Error {
        let said = String::from_utf8_lossy(&output.stderr);
        if said.contains("not a git repository") {
            let folder = self.cwd.display();
            return Error::Because(format!("{folder} is not in a git repository."), json!({ "reason": OUTSIDE }));
        }
        let why = said.lines().find_map(|line| line.strip_prefix("fatal: ").or(line.strip_prefix("error: ")));
        Error::Refused(format!("Git refused: {}", why.unwrap_or(said.trim())))
    }
}

/// The filter a setting is about: `filter.lfs` for `filter.lfs.clean`.
fn filter_of(name: &str) -> Option<&str> {
    let (filter, what) = name.rsplit_once('.')?;
    let is_filter = filter.get(..7).is_some_and(|start| start.eq_ignore_ascii_case("filter."));
    (is_filter && ["clean", "smudge", "process", "required"].contains(&what)).then_some(filter)
}

/// How a client knows that git has nothing to say of a folder.
pub const OUTSIDE: &str = "not-a-repository";

fn line(output: &[u8]) -> String {
    String::from_utf8_lossy(output).trim_end_matches(['\n', '\r']).into()
}

/// The records of an output made with `-z`.
pub fn records(output: &[u8]) -> impl Iterator<Item = &[u8]> {
    output.split(|byte| *byte == 0).filter(|record| !record.is_empty())
}

pub fn routes(routes: &mut Routes) {
    routes.call::<Status, _>(|ctx, ThreadParams { thread_id }| async move {
        let cwd = files::folder(ctx.app, thread_id).await?;
        Reader::of(ctx, thread_id, &cwd)?;
        status(&ctx.app.statuses, &cwd).await.map_err(|error| about(error, thread_id))
    });
    routes.call::<Diff, _>(diff);
}

/// A folder outside a repository is said of a conversation.
fn about(error: Error, thread: ThreadId) -> Error {
    match error {
        Error::Because(message, _) => Error::Because(message, json!({ "reason": OUTSIDE, "threadId": thread })),
        error => error,
    }
}

/// What changed in a folder since its last commit. However many ask at once, git is asked once.
pub async fn status(statuses: &Shared<PathBuf, GitStatus>, cwd: &Path) -> Result<GitStatus> {
    statuses.get(cwd.into(), look(cwd)).await
}

/// The same for whoever just changed something: an answer that others already wait for may be of before that.
pub async fn look(cwd: &Path) -> Result<GitStatus> {
    let git = Git::at(cwd);
    let (status, counts, prefix) = try_join!(
        git.run(["status", "--porcelain=v2", "--branch", "--untracked-files=normal", "-z"]),
        // It fails before the first commit, when no line counts.
        git.finish(["diff-index", "--numstat", "-M", "--no-ext-diff", "--no-textconv", "-z", "HEAD"], &[]),
        git.line(["rev-parse", "--show-prefix"]),
    )?;
    Ok(read_status(&status, &read_counts(&counts.stdout), &prefix))
}

type Counts = HashMap<Vec<u8>, (Option<u32>, Option<u32>)>;

/// `additions TAB deletions TAB path`, where a rename has no path but two more records: its origin and its name.
fn read_counts(output: &[u8]) -> Counts {
    let mut counts = Counts::new();
    let mut records = output.split(|byte| *byte == 0);
    while let Some(record) = records.next() {
        let mut fields = record.splitn(3, |byte| *byte == b'\t');
        let mut number = || str::from_utf8(fields.next()?).ok()?.parse().ok();
        let count = (number(), number());
        let path = match fields.next() {
            Some([]) => records.nth(1),
            path => path,
        };
        counts.extend(path.map(|path| (path.into(), count)));
    }
    counts
}

fn read_status(output: &[u8], counts: &Counts, prefix: &str) -> GitStatus {
    let mut status = GitStatus::default();
    let mut records = records(output);
    while let Some(record) = records.next() {
        let text = String::from_utf8_lossy(record);
        if let Some(header) = text.strip_prefix("# branch.") {
            match header.split_once(' ') {
                Some(("head", head)) if head != "(detached)" => status.branch = Some(head.into()),
                Some(("upstream", upstream)) => status.upstream = Some(upstream.into()),
                Some(("ab", apart)) => {
                    let mut apart = apart.split(' ').map(|count| count[1..].parse().unwrap_or(0));
                    (status.ahead, status.behind) = (apart.next().unwrap_or(0), apart.next().unwrap_or(0));
                }
                _ => {}
            }
            continue;
        }
        // How many fields come before the path, by the kind of the record.
        let fields = match record[0] {
            b'1' => 8,
            b'2' => 9,
            b'u' => 10,
            b'?' => 1,
            _ => continue,
        };
        let Some(path) = record.splitn(fields + 1, |byte| *byte == b' ').nth(fields) else { continue };
        let origin = if record[0] == b'2' { records.next() } else { None };
        let (index, tree) = if record[0] == b'?' { (b'?', b'?') } else { (record[2], record[3]) };
        let (additions, deletions) = counts.get(path).copied().unwrap_or_default();
        let mut change = GitChange {
            path: from(prefix, path),
            status: match if index == b'.' { tree } else { index } {
                _ if record[0] == b'u' => GitChangeStatus::Conflict,
                b'?' => GitChangeStatus::Untracked,
                b'A' => GitChangeStatus::Added,
                b'D' => GitChangeStatus::Deleted,
                b'R' => GitChangeStatus::Renamed,
                b'C' => GitChangeStatus::Copied,
                _ => GitChangeStatus::Modified,
            },
            old_path: origin.map(|origin| from(prefix, origin)),
            staged: index != b'.' && index != b'?',
            additions,
            deletions,
        };
        // What enters the folder from elsewhere is new in it.
        if change.old_path.as_ref().is_some_and(|old| old.starts_with("../")) && !change.path.starts_with("../") {
            change = GitChange {
                old_path: None,
                status: GitChangeStatus::Added,
                additions: None,
                deletions: None,
                ..change
            };
        }
        status.changes.push(change);
    }
    status
}

/// A path git names from the root of the repository, as the folder `prefix` of it names it.
fn from(prefix: &str, path: &[u8]) -> String {
    let path = String::from_utf8_lossy(path);
    let mut folder = prefix;
    let mut up = String::new();
    loop {
        if let Some(rest) = path.strip_prefix(folder) {
            return up + rest;
        }
        up += "../";
        folder = folder.trim_end_matches('/').rfind('/').map_or("", |end| &folder[..=end]);
    }
}

async fn diff(ctx: Ctx, asked: DiffParams) -> Result<GitDiff> {
    let revision = asked.r#ref.filter(|revision| !revision.is_empty()).unwrap_or_else(|| "HEAD".into());
    if revision.starts_with('-') || revision.contains(|letter: char| letter.is_whitespace() || letter == ':') {
        refuse!("{revision} is not a revision.");
    }
    let cwd = files::folder(ctx.app, asked.thread_id).await?;
    let reader = Reader::of(ctx, asked.thread_id, &cwd)?;
    let inside = |what, path| files::inside(&cwd, path).map_err(|_| files::outside(what, path));
    let found = inside("git.diff path", &asked.path)?;
    reader.may(&found.absolute)?;
    let (known, old_path) = match asked.old_path {
        Some(Some(old)) => (Some(GitChangeStatus::Renamed), Some(inside("git.diff oldPath", &old)?.relative)),
        Some(None) => (None, None),
        None => {
            let status = status(&ctx.app.statuses, &cwd).await.map_err(|error| about(error, asked.thread_id))?;
            let change = status.changes.into_iter().find(|change| change.path == found.relative);
            change.map_or((None, None), |change| (Some(change.status), change.old_path))
        }
    };
    let git = Git::at(&cwd);
    let old = old_path.as_ref().unwrap_or(&found.relative);
    reader.may_recall(old)?;
    let old = blob(&git, &revision, old);
    let old = old.await.map_err(|error| about(error, asked.thread_id))?;
    let new = files::side(&found.absolute)?;
    let status = match (&old, &new) {
        (Side::None, Side::None) => refuse!("There is no {}, on disk or at {revision}.", found.relative),
        (Side::Large, _) | (_, Side::Large) => refuse!("{} is too large to compare.", found.relative),
        (Side::None, _) => GitChangeStatus::Added,
        (_, Side::None) => GitChangeStatus::Deleted,
        _ => GitChangeStatus::Modified,
    };
    Ok(files::compare(found.relative, old_path, known.unwrap_or(status), old, new))
}

/// A file as it is at a revision.
async fn blob(git: &Git, revision: &str, path: &str) -> Result<Side> {
    let output = git.finish(["ls-tree", "--long", "-z", revision, "--", path], &[]).await?;
    if !output.status.success() {
        // Before the first commit, everything is new.
        let unborn = revision == "HEAD" && String::from_utf8_lossy(&output.stderr).contains("Not a valid object name");
        return if unborn { Ok(Side::None) } else { Err(git.complaint(&output)) };
    }
    // `mode kind id size TAB path`
    let entry = String::from_utf8_lossy(&output.stdout);
    let fields: Vec<_> = entry.split('\t').next().unwrap_or_default().split_whitespace().collect();
    match fields[..] {
        [_, "blob", id, size] if size.parse::<u64>().is_ok_and(|size| size <= files::COMPARED) => {
            Ok(Side::Some(git.run(["cat-file", "blob", id]).await?))
        }
        [_, "blob", ..] => Ok(Side::Large),
        _ => Ok(Side::None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_is_read_from_the_folder_that_asks() {
        let counts = read_counts(b"2\t1\tsub/a b.txt\0-\t-\tpic.png\x003\t0\t\0old.rs\0sub/new.rs\0");
        assert_eq!(counts[&b"sub/new.rs"[..]], (Some(3), Some(0)));
        assert_eq!(counts[&b"pic.png"[..]], (None, None));
        let output = b"# branch.oid 1\0# branch.head main\0# branch.upstream origin/main\0# branch.ab +1 -2\0\
            1 .M N... 100644 100644 100644 a b sub/a b.txt\0\
            2 R. N... 100644 100644 100644 a b R90 sub/new.rs\0old.rs\0\
            u UU N... 100644 100644 100644 100644 a b c top.md\0? sub/\xff.txt\0";
        let status = read_status(output, &counts, "sub/");
        assert_eq!((status.branch.as_deref(), status.ahead, status.behind), (Some("main"), 1, 2));
        let seen: Vec<_> = status.changes.iter().map(|c| (c.path.as_str(), c.status, c.staged, c.additions)).collect();
        assert_eq!(
            seen,
            [
                ("a b.txt", GitChangeStatus::Modified, false, Some(2)),
                ("new.rs", GitChangeStatus::Added, true, None),
                ("../top.md", GitChangeStatus::Conflict, true, None),
                ("\u{fffd}.txt", GitChangeStatus::Untracked, false, None),
            ]
        );
        assert_eq!(from("a/b/", b"a/c/d"), "../c/d");
        assert_eq!(from("", b"a/c"), "a/c");
    }
}
