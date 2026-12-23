//! What changed in a folder since its last commit, read from what git prints.

use super::{Git, records};
use crate::{App, error::Result, shared::Shared};
use api::{
    ThreadId,
    git::{GitChange, GitChangeStatus, GitStatus},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};
use tokio::try_join;

/// What changed in a folder since its last commit. However many ask at once, git is asked once.
pub async fn status(statuses: &Shared<PathBuf, GitStatus>, cwd: &Path) -> Result<GitStatus> {
    look(statuses, Git::at(cwd), cwd).await
}

/// The same for a conversation.
pub(super) async fn of(app: &'static App, thread: ThreadId, cwd: &Path) -> Result<GitStatus> {
    look(&app.statuses, Git::at(cwd).of(thread), cwd).await
}

async fn look(statuses: &Shared<PathBuf, GitStatus>, git: Git, cwd: &Path) -> Result<GitStatus> {
    let look = async {
        let (status, counts, prefix) = try_join!(
            git.run(["status", "--porcelain=v2", "--branch", "--untracked-files=normal", "-z"]),
            // It fails before the first commit, when no line counts.
            git.finish(["diff-index", "--numstat", "-M", "--no-ext-diff", "--no-textconv", "-z", "HEAD"], &[]),
            git.line(["rev-parse", "--show-prefix"]),
        )?;
        Ok(read_status(&status, &read_counts(&counts.stdout), &prefix))
    };
    statuses.get(cwd.into(), look).await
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
