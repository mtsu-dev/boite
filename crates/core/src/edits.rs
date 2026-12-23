//! What an agent changed in a folder that is in no repository, read from its own calls: there is no commit to compare
//! with, so the file as it was is the file as it is with every edit undone, the last one first.

use crate::{
    App,
    error::{Result, refuse},
    files::{self, Reader, Side},
    messages,
};
use api::{
    ThreadId,
    files::{AgentDiff, Changed},
    git::{GitChange, GitChangeStatus},
    messages::{Document, Tool},
};
use std::{collections::BTreeMap, path::Path};

/// More pairs of lines than this are not compared.
const PAIRS: usize = 1 << 20;

/// What calls wrote in a file, in order: the text that was there and the one that took its place.
type Edits = Vec<(String, String)>;

fn edits(app: &'static App, thread: ThreadId, cwd: &Path) -> Result<BTreeMap<String, Edits>> {
    let mut edits = BTreeMap::<String, Edits>::new();
    for Tool { documents, .. } in app.read(|view| messages::done(view, thread))? {
        for document in documents {
            if let Document::Diff { path, old_text, new_text } = document
                && let Ok(found) = files::inside(cwd, &path)
            {
                edits.entry(found.relative).or_default().push((old_text, new_text));
            }
        }
    }
    Ok(edits)
}

/// The file before its first edit, or nothing when it was changed by something else since.
fn undone(edits: &Edits, now: &str) -> Option<String> {
    edits.iter().rev().try_fold(now.to_string(), |text, (old, new)| match text.find(new.as_str()) {
        _ if text == *new => Some(old.clone()),
        Some(at) if !new.is_empty() => Some([&text[..at], old, &text[at + new.len()..]].concat()),
        _ => None,
    })
}

fn compared(cwd: &Path, path: &str, edits: &Edits) -> Result<AgentDiff> {
    let side = files::side(&cwd.join(path))?;
    let now = if let Side::Some(bytes) = &side { String::from_utf8_lossy(bytes).into_owned() } else { String::new() };
    let before = undone(edits, &now);
    let (partial, is_gone) = (before.is_none(), matches!(side, Side::None));
    let (old, new) = match before {
        Some(old) => (if old.is_empty() { Side::None } else { Side::Some(old.into()) }, side),
        None => {
            let joined = |side: fn(&(String, String)) -> &str| edits.iter().map(side).collect::<Vec<_>>().join("\n");
            (Side::Some(joined(|edit| &edit.0).into()), Side::Some(joined(|edit| &edit.1).into()))
        }
    };
    let status = match (&old, &new) {
        (Side::None, _) => GitChangeStatus::Added,
        _ if is_gone => GitChangeStatus::Deleted,
        _ => GitChangeStatus::Modified,
    };
    Ok(AgentDiff { diff: files::compare(path.into(), None, status, old, new), partial })
}

/// How many lines came and how many went, unless there are too many to compare each with each.
fn counted(old: &str, new: &str) -> Option<(u32, u32)> {
    let (mut old, mut new): (Vec<_>, Vec<_>) = (old.lines().collect(), new.lines().collect());
    let same = old.iter().zip(&new).take_while(|(old, new)| old == new).count();
    (old, new) = (old.split_off(same), new.split_off(same));
    while !old.is_empty() && old.last() == new.last() {
        old.pop();
        new.pop();
    }
    if old.len() * new.len() > PAIRS {
        return None;
    }
    // The most lines that what was read of `old` shares, in order, with each beginning of `new`.
    let mut shared = vec![0; new.len() + 1];
    for line in &old {
        let mut before = 0;
        for (at, other) in new.iter().enumerate() {
            let above = shared[at + 1];
            shared[at + 1] = if line == other { before + 1 } else { above.max(shared[at]) };
            before = above;
        }
    }
    let kept = shared[new.len()];
    Some(((new.len() - kept) as u32, (old.len() - kept) as u32))
}

pub fn changes(app: &'static App, thread: ThreadId, cwd: &Path) -> Result<Changed> {
    let mut changes = vec![];
    for (path, edits) in edits(app, thread, cwd)? {
        let AgentDiff { diff, partial } = compared(cwd, &path, &edits)?;
        if diff.old_text == diff.new_text && !diff.binary {
            continue;
        }
        let [old, new] = [&diff.old_text, &diff.new_text].map(|text| text.as_deref().unwrap_or_default());
        let counts = if diff.binary || diff.truncated || partial { None } else { counted(old, new) };
        changes.push(GitChange {
            path,
            status: diff.status,
            old_path: None,
            staged: false,
            additions: counts.map(|(come, _)| come),
            deletions: counts.map(|(_, gone)| gone),
        });
    }
    Ok(Changed { changes })
}

pub fn diff(app: &'static App, reader: &Reader, thread: ThreadId, cwd: &Path, path: &str) -> Result<AgentDiff> {
    let found = files::inside(cwd, ("files.changeDiff path", path))?;
    reader.may(&found.absolute)?;
    match edits(app, thread, cwd)?.get(&found.relative) {
        Some(edits) => compared(cwd, &found.relative, edits),
        None => refuse!(
            { "field": "path", "path": path, "expected": "a path files.changes lists" },
            "files.changeDiff: no call of this thread changed {path}"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::{counted, undone};

    #[test]
    fn edits_are_undone_from_the_last() {
        let edits = |edits: &[(&str, &str)]| edits.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        assert_eq!(undone(&edits(&[("", "one\n"), ("one", "two")]), "two\n").as_deref(), Some(""));
        assert_eq!(undone(&edits(&[("b", "x")]), "a x c").as_deref(), Some("a b c"));
        assert_eq!(undone(&edits(&[("b", "x")]), "something else"), None);
    }

    #[test]
    fn only_the_lines_that_differ_are_counted() {
        assert_eq!(counted("", "one\ntwo\n"), Some((2, 0)));
        assert_eq!(counted("a\nb\nc\nd\n", "a\nB\nc\nD\ne\n"), Some((3, 2)));
        assert_eq!(counted("same\n", "same\n"), Some((0, 0)));
        let far = |word: &str| (0..1100).map(|at| format!("{word} {at}\n")).collect::<String>();
        assert_eq!(counted(&far("old"), &far("new")), None);
    }
}
