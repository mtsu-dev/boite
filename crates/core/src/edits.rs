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
    messages::{Document, Gone, Tool},
    steps::Deed,
};
use serde_json::Value;
use std::{collections::BTreeMap, path::Path};

/// More pairs of lines than this are not compared.
const PAIRS: usize = 4_000_000;

/// What a call did to a file.
#[derive(Clone, Debug, PartialEq)]
enum Edit {
    /// It put one text in the place of another, once or wherever that was.
    Change { old: String, new: String, everywhere: bool },
    /// It wrote all of it.
    Write,
    /// It took it away, and may have said what was in it.
    Delete(Option<String>),
    /// It does not say.
    Unknown,
}

/// What calls did to the files of a folder, in order.
fn edits(app: &'static App, thread: ThreadId, cwd: &Path) -> Result<BTreeMap<String, Vec<Edit>>> {
    let mut edits = BTreeMap::<String, Vec<Edit>>::new();
    for call in app.read(|view| messages::done(view, thread))? {
        for (path, edit) in of(call) {
            if let Ok(found) = files::inside(cwd, &path) {
                edits.entry(found.relative).or_default().push(edit);
            }
        }
    }
    Ok(edits)
}

/// The files that a call names, and what it did to each.
fn of(call: Tool) -> Vec<(String, Edit)> {
    let is_gone = call.gone == Some(Gone::Details);
    let mut edits = told(call);
    if is_gone {
        edits.iter_mut().for_each(|(_, edit)| *edit = Edit::Unknown);
    }
    edits
}

/// The same as the call tells it. Some agents show what changed, others say it in the input.
fn told(call: Tool) -> Vec<(String, Edit)> {
    let everywhere = call.input["replace_all"] == true;
    let edit = |document| match document {
        Document::Diff { path, old_text, .. } if old_text.is_empty() => Some((path, Edit::Write)),
        Document::Diff { path, old_text: old, new_text: new } => Some((path, Edit::Change { old, new, everywhere })),
        Document::Markdown { .. } | Document::Image { .. } => None,
    };
    let shown: Vec<_> = call.documents.into_iter().filter_map(edit).collect();
    if !shown.is_empty() {
        return shown;
    }
    if let Some(changes) = call.input["changes"].as_array() {
        return changes.iter().flat_map(patched).collect();
    }
    if call.input_text.flatten().is_some() {
        return vec![];
    }
    if let Some(edit) = messages::edited(&call.input).and_then(edit) {
        return vec![edit];
    }
    let is_edit = Deed::named(&call.name) == Some(Deed::Edit) && call.input.get("grantRoot").is_none();
    let path = ["file_path", "path"].into_iter().find_map(|name| call.input[name].as_str());
    path.filter(|path| is_edit && !path.is_empty()).map(|path| (path.into(), Edit::Unknown)).into_iter().collect()
}

/// One entry of a patch: a file that came or went as it is, or what changed in one, hunk by hunk.
fn patched(change: &Value) -> Vec<(String, Edit)> {
    let Some(path) = change["path"].as_str().filter(|path| !path.is_empty()) else { return vec![] };
    let (kind, diff) = (&change["kind"], change["diff"].as_str());
    let edits = match kind["type"].as_str().or(kind.as_str()) {
        Some("add") if diff.is_some() => vec![Edit::Write],
        Some("add") => vec![Edit::Unknown],
        Some("delete") => vec![Edit::Delete(diff.map(String::from))],
        _ => match kind["move_path"].as_str().filter(|to| !to.is_empty()) {
            // Nobody said all that is in the other place.
            Some(to) => return vec![(path.into(), Edit::Delete(None)), (to.into(), Edit::Unknown)],
            None => diff.map(hunks).filter(|hunks| !hunks.is_empty()).unwrap_or_else(|| vec![Edit::Unknown]),
        },
    };
    edits.into_iter().map(|edit| (path.to_string(), edit)).collect()
}

/// The hunks of a patch: what was there with the lines around it, and what took its place.
fn hunks(patch: &str) -> Vec<Edit> {
    // How many lines the header says are still to come: `--- a note` may be one that went, and no header.
    let (mut left, mut is_open) = ([0; 2], false);
    let mut found: Vec<[Vec<&str>; 2]> = vec![];
    for line in patch.lines() {
        if line.starts_with("@@") {
            (left, is_open) = (lengths(line).unwrap_or_default(), true);
            found.push(Default::default());
            continue;
        }
        is_open &= left != [0; 2] || !["diff --git", "--- ", "+++ "].iter().any(|start| line.starts_with(start));
        let Some(sides) = found.last_mut().filter(|_| is_open) else { continue };
        let is_in = match line.chars().next() {
            Some('-') => [true, false],
            Some('+') => [false, true],
            Some(' ') | None => [true, true],
            Some(_) => continue,
        };
        for ((side, left), _) in sides.iter_mut().zip(&mut left).zip(is_in).filter(|(_, is_in)| *is_in) {
            side.push(line.get(1..).unwrap_or_default());
            *left = left.saturating_sub(1);
        }
    }
    let edit =
        |[old, new]: [Vec<&str>; 2]| Edit::Change { old: old.join("\n"), new: new.join("\n"), everywhere: false };
    found.into_iter().map(edit).collect()
}

/// How many lines a hunk has on each side: `@@ -1,3 +1 @@` has three and one.
fn lengths(header: &str) -> Option<[u32; 2]> {
    let (old, new) = header.strip_prefix("@@ -")?.split_once(" @@")?.0.split_once(" +")?;
    let length = |range: &str| range.split_once(',').map_or(Some(1), |(_, length)| length.parse().ok());
    Some([length(old)?, length(new)?])
}

/// The file before its first edit: `Some(None)` when there was none, and nothing when it was changed by something else
/// since, or by a call that does not say how.
fn undone(edits: &[Edit], now: Option<&str>) -> Option<Option<String>> {
    if edits.first() == Some(&Edit::Write) {
        return Some(None);
    }
    edits.iter().rev().try_fold(now.map(String::from), |text, edit| match edit {
        Edit::Change { old, new, everywhere } => {
            let text = text?;
            // Lines are quoted without the end that they have in a file of Windows.
            let of_windows = |text: &str| text.replace("\r\n", "\n").replace('\n', "\r\n");
            let as_there = || back(&text, &of_windows(old), &of_windows(new), *everywhere);
            let is_of_windows = text.contains("\r\n");
            back(&text, old, new, *everywhere).or_else(|| is_of_windows.then(as_there).flatten()).map(Some)
        }
        Edit::Delete(Some(text)) => Some(Some(text.clone())),
        Edit::Write | Edit::Delete(None) | Edit::Unknown => None,
    })
}

/// A text with the old one back in the place of the new one. One that is there twice does not say which was changed.
fn back(text: &str, old: &str, new: &str, everywhere: bool) -> Option<String> {
    if text == new {
        return Some(old.into());
    }
    let is_found = !new.is_empty() && if everywhere { text.contains(new) } else { is_once(text, new) };
    is_found.then(|| text.replace(new, old))
}

fn is_once(text: &str, part: &str) -> bool {
    text.find(part).is_some_and(|at| Some(at) == text.rfind(part))
}

fn compared(cwd: &Path, path: &str, edits: &[Edit]) -> Result<AgentDiff> {
    let side = files::side(&cwd.join(path))?;
    let now = if let Side::Some(bytes) = &side { Some(String::from_utf8_lossy(bytes)) } else { None };
    let before = undone(edits, now.as_deref()).filter(|_| !matches!(side, Side::Large));
    let status = match (&before, &side) {
        (Some(None), _) => GitChangeStatus::Added,
        (None, Side::Large) if edits.first() == Some(&Edit::Write) => GitChangeStatus::Added,
        (_, Side::None) => GitChangeStatus::Deleted,
        _ => GitChangeStatus::Modified,
    };
    let partial = before.is_none();
    let known = |text: Option<String>| text.map_or(Side::None, |text| Side::Some(text.into()));
    let (old, new) = match before {
        Some(old) => (known(old), side),
        // What the calls say of themselves is left.
        None => {
            let changes = edits.iter().filter_map(|edit| match edit {
                Edit::Change { old, new, .. } => Some((old.as_str(), new.as_str())),
                _ => None,
            });
            let (olds, news): (Vec<_>, Vec<_>) = changes.unzip();
            let deleted = edits.iter().rev().find_map(|edit| match edit {
                Edit::Delete(text) => Some(text.clone()),
                _ => None,
            });
            match olds.is_empty() {
                true => (known(deleted.flatten()), side),
                false => (known(Some(olds.join("\n"))), known(Some(news.join("\n")))),
            }
        }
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

/// All of them, but those that whoever asks may not read.
pub fn changes(app: &'static App, reader: &Reader, thread: ThreadId, cwd: &Path) -> Result<Changed> {
    let mut changes = vec![];
    for (path, edits) in edits(app, thread, cwd)? {
        if reader.may(&cwd.join(&path)).is_err() {
            continue;
        }
        let AgentDiff { diff, partial } = compared(cwd, &path, &edits)?;
        if diff.old_text == diff.new_text && !diff.binary && !partial {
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
    use super::*;
    use serde_json::json;

    fn change(old: &str, new: &str) -> Edit {
        Edit::Change { old: old.into(), new: new.into(), everywhere: false }
    }

    #[test]
    fn edits_are_undone_from_the_last() {
        let everywhere = Edit::Change { old: "c".into(), new: "a".into(), everywhere: true };
        let gone = Edit::Delete(Some("b\n".into()));
        let cases = [
            (vec![Edit::Write, change("one", "two")], Some("two\n"), Some(None)),
            (vec![change("b", "x"), change("c", "y")], Some("a x y"), Some(Some("a b c"))),
            (vec![everywhere], Some("a b a"), Some(Some("c b c"))),
            (vec![change("one\ntwo", "one\n2")], Some("one\r\n2\r\n"), Some(Some("one\r\ntwo\r\n"))),
            (vec![change("a", "b"), gone], None, Some(Some("a\n"))),
            (vec![change("b", "x")], Some("something else"), None),
            (vec![change("false", "true")], Some("flag = true\nother = true\n"), None),
            (vec![Edit::Unknown], Some("x"), None),
            (vec![Edit::Delete(None)], None, None),
        ];
        for (edits, now, wanted) in cases {
            assert_eq!(undone(&edits, now), wanted.map(|text| text.map(String::from)), "{edits:?}");
        }
    }

    #[test]
    fn a_patch_is_an_edit_for_each_hunk() {
        let two = "--- a/f\n+++ b/f\n@@ -1 +1 @@\n-a\n+b\n@@ -9 +9 @@\n c\n-d\n\\ No newline at end of file\n";
        assert_eq!(hunks(two), [change("a", "b"), change("c\nd", "c")]);
        let note = "--- a/q.sql\n+++ b/q.sql\n@@ -1,3 +1,2 @@\n a\n--- old note\n c\n--- a/r.sql\n+++ b/r.sql\n";
        assert_eq!(hunks(note), [change("a\n-- old note\nc", "a\nc")]);
        assert_eq!(hunks("@@ -1,1 +1,2 @@\n a\n+++ new note\n"), [change("a", "a\n++ new note")]);
    }

    #[test]
    fn each_agent_says_what_it_changed_in_its_own_way() {
        let call = |name: &str, input: Value| of(Tool { name: name.into(), input, ..Tool::default() });
        let patch = json!({ "changes": [
            { "path": "new", "kind": { "type": "add" }, "diff": "hello\n" },
            { "path": "old", "kind": { "type": "delete" }, "diff": "bye\n" },
            { "path": "here", "kind": { "type": "update", "move_path": null }, "diff": "@@ -1,2 +1,2 @@\n keep\n-one\n+two\n" },
            { "path": "from", "kind": { "type": "update", "move_path": "to" }, "diff": "" },
        ] });
        let wanted = [
            ("new", Edit::Write),
            ("old", Edit::Delete(Some("bye\n".into()))),
            ("here", change("keep\none", "keep\ntwo")),
            ("from", Edit::Delete(None)),
            ("to", Edit::Unknown),
        ];
        assert_eq!(call("ApplyPatch", patch), wanted.map(|(path, edit)| (path.to_string(), edit)));
        let cases = [
            ("edit", json!({ "path": "a", "old_string": "p", "new_string": "q" }), Some(change("p", "q"))),
            ("write", json!({ "path": "a", "content": "b\n" }), Some(Edit::Write)),
            ("edit", json!({ "path": "a", "edits": [{ "oldText": "p", "newText": "q" }] }), Some(Edit::Unknown)),
            ("read", json!({ "path": "a" }), None),
            ("bash", json!({ "command": "ls", "path": "a" }), None),
        ];
        for (name, input, wanted) in cases {
            let wanted: Vec<_> = wanted.map(|edit| ("a".to_string(), edit)).into_iter().collect();
            assert_eq!(call(name, input), wanted, "{name}");
        }
        // The start of a text is not what was there.
        let input = json!({ "path": "a", "old_string": "p", "new_string": "q" });
        let cut = Tool { name: "edit".into(), input, gone: Some(Gone::Details), ..Tool::default() };
        assert_eq!(of(cut), [("a".to_string(), Edit::Unknown)]);
    }

    #[test]
    fn only_the_lines_that_differ_are_counted() {
        assert_eq!(counted("", "one\ntwo\n"), Some((2, 0)));
        assert_eq!(counted("a\nb\nc\nd\n", "a\nB\nc\nD\ne\n"), Some((3, 2)));
        assert_eq!(counted("same\n", "same\n"), Some((0, 0)));
        let far = |word: &str, lines| (0..lines).map(|at| format!("{word} {at}\n")).collect::<String>();
        assert_eq!(counted(&far("old", 2000), &far("new", 2000)), Some((2000, 2000)));
        assert_eq!(counted(&far("old", 2001), &far("new", 2001)), None);
    }
}
