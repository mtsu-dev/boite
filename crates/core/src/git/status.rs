//! What changed in a folder since its last commit, read from what git prints.

use super::{Git, OUTSIDE, records};
use crate::{
    App,
    error::{Result, refuse},
};
use api::{
    ThreadId,
    git::{GitChange, GitChangeStatus, GitStatus},
};
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::try_join;

/// How many files of new folders are listed. A folder with more than what is left of them stays one line.
const LISTED: usize = 1000;
/// How long git may look into new folders: one that holds all that a build fetched is not worth more.
const INTO: Duration = Duration::from_secs(3);
/// How long they stay one line each after that, before git is asked again.
const AGAIN: Duration = Duration::from_secs(10 * 60);

/// The folders whose new ones git could not get through in time, and when that was.
pub type Vast = Mutex<HashMap<PathBuf, Instant>>;

/// What changed in the folder of a conversation since its last commit, each file of a new folder by its name. However
/// many ask at once, git is asked once.
pub(super) async fn of(app: &'static App, thread: ThreadId, cwd: &Path) -> Result<GitStatus> {
    let find = async {
        let git = Git::at(cwd).of(thread);
        let found = ask(&git).await?;
        // A repository around that ignores the folder says nothing of what changes in it.
        if !found.prefix.is_empty() && is_ignored(&git).await? {
            refuse!(
                { "reason": OUTSIDE, "threadId": thread },
                "the working directory of thread {thread} is ignored by the git repository around it"
            );
        }
        let new = new_files(app, &git, cwd, &found).await;
        Ok(read_status(&found, &new))
    };
    app.statuses.get(cwd.into(), find).await
}

/// The same for whoever just changed something: an answer that others already wait for may be of before that. A new
/// folder is one change.
pub async fn look(cwd: &Path) -> Result<GitStatus> {
    Ok(read_status(&ask(&Git::at(cwd)).await?, &[]))
}

/// What git says of a folder.
#[derive(Default)]
struct Told {
    status: Vec<u8>,
    counts: Counts,
    /// The folder from the root of the repository, with a `/` at its end. Empty for the root.
    prefix: Vec<u8>,
}

async fn is_ignored(git: &Git) -> Result<bool> {
    Ok(git.ask(["--no-literal-pathspecs", "check-ignore", "--quiet", "."]).await?.is_some())
}

/// The files of the folders that git knows nothing of, from the root of the repository and in order.
async fn new_files(app: &App, git: &Git, cwd: &Path, told: &Told) -> Vec<Vec<u8>> {
    let is_folder = |record: &&[u8]| record.starts_with(b"? ") && record.ends_with(b"/");
    let folders: Vec<_> =
        records(&told.status).filter(is_folder).map(|record| from(&told.prefix, &record[2..])).collect();
    let is_vast = || {
        let mut vast = app.vast.lock();
        vast.retain(|_, since| since.elapsed() < AGAIN);
        vast.contains_key(cwd)
    };
    if folders.is_empty() || folders.len() > LISTED || is_vast() {
        return vec![];
    }
    let args = ["ls-files", "--others", "--exclude-standard", "--full-name", "-z", "--"].map(Into::into);
    let args = args.into_iter().chain(folders.iter().map(|folder| host::path_of(folder)));
    let began = Instant::now();
    // Without an answer each folder stays one line.
    let files = git.clone().within(INTO).run(args).await.unwrap_or_else(|_| {
        if began.elapsed() >= INTO {
            app.vast.lock().insert(cwd.into(), Instant::now());
        }
        vec![]
    });
    let mut files: Vec<_> = records(&files).map(Vec::from).collect();
    files.sort_unstable();
    files
}

async fn ask(git: &Git) -> Result<Told> {
    let (status, counts, mut prefix) = try_join!(
        git.run(["status", "--porcelain=v2", "--branch", "--untracked-files=normal", "-z"]),
        // It fails before the first commit, when no line counts.
        git.finish(["diff-index", "--numstat", "-M", "--no-ext-diff", "--no-textconv", "-z", "HEAD"], &[]),
        git.run(["rev-parse", "--show-prefix"]),
    )?;
    prefix.truncate(prefix.trim_ascii_end().len());
    Ok(Told { status, counts: read_counts(&counts.stdout), prefix })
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

/// `new` holds the files of the new folders, in order.
fn read_status(told: &Told, new: &[Vec<u8>]) -> GitStatus {
    let Told { status: output, counts, prefix } = told;
    let mut status = GitStatus::default();
    let mut left = LISTED;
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
            path: shown(prefix, path),
            status: match if index == b'.' { tree } else { index } {
                _ if record[0] == b'u' => GitChangeStatus::Conflict,
                b'?' => GitChangeStatus::Untracked,
                b'A' => GitChangeStatus::Added,
                b'D' => GitChangeStatus::Deleted,
                b'R' => GitChangeStatus::Renamed,
                b'C' => GitChangeStatus::Copied,
                _ => GitChangeStatus::Modified,
            },
            old_path: origin.map(|origin| shown(prefix, origin)),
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
        let files = if path.ends_with(b"/") { inside(new, path) } else { &[] };
        if files.is_empty() || files.len() > left {
            status.changes.push(change);
            continue;
        }
        left -= files.len();
        status.changes.extend(files.iter().map(|file| GitChange { path: shown(prefix, file), ..change.clone() }));
    }
    status
}

/// Those of some files in order that are in a folder.
fn inside<'a>(files: &'a [Vec<u8>], folder: &[u8]) -> &'a [Vec<u8>] {
    let files = &files[files.partition_point(|file| &**file < folder)..];
    &files[..files.partition_point(|file| file.starts_with(folder))]
}

fn shown(prefix: &[u8], path: &[u8]) -> String {
    String::from_utf8_lossy(&from(prefix, path)).into()
}

/// A path git names from the root of the repository, as the folder `prefix` of it names it.
fn from(prefix: &[u8], path: &[u8]) -> Vec<u8> {
    let mut folder = prefix;
    let mut up = vec![];
    loop {
        if let Some(rest) = path.strip_prefix(folder) {
            up.extend(rest);
            // The folder itself, where git knows nothing of all that is in it.
            return if up.is_empty() { b"./".into() } else { up };
        }
        up.extend(b"../");
        let around = folder.strip_suffix(b"/").unwrap_or(folder);
        folder = around.iter().rposition(|byte| *byte == b'/').map_or(&[], |end| &folder[..=end]);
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
        let status = b"# branch.oid 1\0# branch.head main\0# branch.upstream origin/main\0# branch.ab +1 -2\0\
            1 .M N... 100644 100644 100644 a b sub/a b.txt\0\
            2 R. N... 100644 100644 100644 a b R90 sub/new.rs\0old.rs\0\
            u UU N... 100644 100644 100644 100644 a b c top.md\0? sub/\xff.txt\0";
        let status = read_status(&Told { status: status.into(), counts, prefix: b"sub/".into() }, &[]);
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
        assert_eq!(shown(b"a/b/", b"a/c/d"), "../c/d");
        assert_eq!(shown(b"", b"a/c"), "a/c");
        assert_eq!(shown(b"a/b/", b"a/b/"), "./", "a folder that is new has a name of its own");
    }

    #[test]
    fn a_new_folder_is_its_files_unless_they_are_too_many() {
        let told = Told { status: b"? big/\0? docs/\0? docs.txt\0? odd/\0".into(), ..Told::default() };
        let mut new: Vec<Vec<u8>> = (0..=LISTED).map(|nth| format!("big/{nth:04}").into()).collect();
        new.extend([b"docs/a.md".into(), b"docs/b/c.md".into()]);
        let status = read_status(&told, &new);
        let seen: Vec<_> = status.changes.iter().map(|change| &*change.path).collect();
        assert_eq!(seen, ["big/", "docs/a.md", "docs/b/c.md", "docs.txt", "odd/"]);
    }
}
