//! What an agent changed in a folder that is in no repository, read from its own calls: there is no commit to compare
//! with, so the file as it was is the file as it is with every edit undone, the last one first.

use crate::{
    App,
    error::{Result, refuse},
    files::{self, Side},
    messages,
    router::Ctx,
};
use api::{
    ThreadId,
    files::{AgentDiff, Changed},
    git::{GitChange, GitChangeStatus},
    messages::{Document, Tool},
};
use std::{collections::BTreeMap, path::Path};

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
    let partial = before.is_none();
    let (old, new) = match before {
        Some(old) => (if old.is_empty() { Side::None } else { Side::Some(old.into()) }, side),
        None => {
            let joined = |side: fn(&(String, String)) -> &str| edits.iter().map(side).collect::<Vec<_>>().join("\n");
            (Side::Some(joined(|edit| &edit.0).into()), Side::Some(joined(|edit| &edit.1).into()))
        }
    };
    let status = match (&old, &new) {
        (Side::None, _) => GitChangeStatus::Added,
        (_, Side::None) => GitChangeStatus::Deleted,
        _ => GitChangeStatus::Modified,
    };
    Ok(AgentDiff { diff: files::compare(path.into(), None, status, old, new), partial })
}

pub fn changes(app: &'static App, thread: ThreadId, cwd: &Path) -> Result<Changed> {
    let mut changes = vec![];
    for (path, edits) in edits(app, thread, cwd)? {
        let AgentDiff { diff, .. } = compared(cwd, &path, &edits)?;
        if diff.old_text == diff.new_text && !diff.binary {
            continue;
        }
        changes.push(GitChange {
            path,
            status: diff.status,
            old_path: None,
            staged: false,
            additions: None,
            deletions: None,
        });
    }
    Ok(Changed { changes })
}

pub fn diff(ctx: Ctx, thread: ThreadId, cwd: &Path, path: &str) -> Result<AgentDiff> {
    let found = files::inside(cwd, path)?;
    files::allowed(ctx, &found.absolute)?;
    match edits(ctx.app, thread, cwd)?.get(&found.relative) {
        Some(edits) => compared(cwd, &found.relative, edits),
        None => refuse!("No call of this conversation changed {path}."),
    }
}

#[cfg(test)]
mod tests {
    use super::undone;

    #[test]
    fn edits_are_undone_from_the_last() {
        let edits = |edits: &[(&str, &str)]| edits.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        assert_eq!(undone(&edits(&[("", "one\n"), ("one", "two")]), "two\n").as_deref(), Some(""));
        assert_eq!(undone(&edits(&[("b", "x")]), "a x c").as_deref(), Some("a b c"));
        assert_eq!(undone(&edits(&[("b", "x")]), "something else"), None);
    }
}
