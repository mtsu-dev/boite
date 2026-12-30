//! What a call changed, for an export that wants nothing else of it: one log can weigh more than the conversation.

use api::messages::{Document, Gone, Tool, ToolStatus};
use serde_json::{Map, Value, json};
use std::mem::take;

/// The call without all that is no change of a file.
pub fn only(mut call: Tool) -> Tool {
    let (input, output, typed) = (call.input.take(), call.output.take(), call.input_text.take().flatten());
    let mut documents = take(&mut call.documents);
    let bare = Tool { deed: None, lines: None, summary: None, user_run: None, ..call };
    if bare.status != ToolStatus::Done || bare.gone == Some(Gone::Details) {
        return bare;
    }
    documents.retain(|document| matches!(document, Document::Diff { .. }));
    if documents.is_empty() && typed.is_none() {
        documents.extend(edited(&input));
    }
    let output = output.and_then(|output| patches(&output));
    Tool { input: changes(&input, typed), output, documents, ..bare }
}

/// The edit that the input of a call is, when it says it in words of its own. A command that happens to name a file is
/// none.
pub fn edited(input: &Value) -> Option<Document> {
    let text = |name: &str| input.get(name)?.as_str().map(String::from);
    if input.get("command").or(input.get("cmd")).is_some() {
        return None;
    }
    let path = ["file_path", "path", "notebook_path", "grantRoot"].into_iter().find_map(text);
    let (old, new) = (text("old_string"), text("new_string"));
    let whole = old.is_none().then(|| text("content").or(text("contents"))).flatten();
    let new_text = new.or(whole).or(old.is_some().then(String::new))?;
    Some(Document::Diff { path: path.filter(|path| !path.is_empty())?, old_text: old.unwrap_or_default(), new_text })
}

/// The patches in what a call was given.
fn changes(input: &Value, typed: Option<String>) -> Value {
    let mut kept = Map::new();
    if let Some(patch) = input["command"].as_str().and_then(patches) {
        kept.insert("command".into(), patch.into());
    }
    let says = |change: &&Value| {
        let of =
            |kind: &Value| kind["type"].as_str().or(kind.as_str()).is_some_and(|kind| matches!(kind, "add" | "delete"));
        change["path"].as_str().is_some_and(|path| !path.is_empty())
            && change["diff"].as_str().is_some_and(|diff| !diff.is_empty() || of(&change["kind"]))
    };
    let only = |change: &Value| {
        let mut kept = json!({ "path": change["path"], "diff": change["diff"] });
        if let Some(kind) = change.get("kind") {
            kept["kind"] = kind.clone();
        }
        kept
    };
    let changes = input["changes"].as_array().into_iter().flatten().filter(says).map(only).collect::<Vec<_>>();
    if !changes.is_empty() {
        kept.insert("changes".into(), changes.into());
    }
    if !kept.is_empty() {
        return kept.into();
    }
    input.as_str().or(typed.as_deref()).and_then(patches).map_or(Value::Null, Value::from)
}

/// Every patch in a text, without the lines around them.
fn patches(text: &str) -> Option<String> {
    let mut lines = Lines { text, at: 0 };
    let mut found = vec![];
    while let Some(line) = lines.peek() {
        let start = lines.at;
        let is_patch = match line {
            "*** Begin Patch" => lines.applied(),
            line if line.starts_with("diff --git ") || line.starts_with("--- ") => lines.unified(),
            _ => false,
        };
        if is_patch {
            let patch = &text[start..lines.at];
            found.push(patch.strip_suffix('\n').unwrap_or(patch));
        } else {
            lines.at = start;
            lines.take(|_| true);
        }
    }
    (!found.is_empty()).then(|| found.join("\n\n"))
}

/// The lines of a text from a place on.
struct Lines<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Lines<'a> {
    fn peek(&self) -> Option<&'a str> {
        let line = self.text[self.at..].split_inclusive('\n').next()?;
        let line = line.strip_suffix('\n').unwrap_or(line);
        Some(line.strip_suffix('\r').unwrap_or(line))
    }

    /// The next line, if it is one of these.
    fn take(&mut self, wanted: impl Fn(&str) -> bool) -> Option<&'a str> {
        let line = self.peek().filter(|line| wanted(line))?;
        self.at = self.text[self.at..].find('\n').map_or(self.text.len(), |end| self.at + end + 1);
        Some(line)
    }

    /// A patch in the words of `apply_patch`, up to its last line.
    fn applied(&mut self) -> bool {
        let is_body = |line: &str| {
            line.is_empty()
                || line.starts_with(['+', '-', ' '])
                || line == "@@"
                || [
                    "@@ ",
                    "*** Add File: ",
                    "*** Delete File: ",
                    "*** Update File: ",
                    "*** Move to: ",
                    "*** End of File",
                ]
                .iter()
                .any(|start| line.starts_with(start))
        };
        self.take(|_| true);
        let is_named = self.peek().is_some_and(|line| line.starts_with("*** ") && is_body(line));
        while self.take(is_body).is_some() {}
        is_named && self.take(|line| line == "*** End Patch").is_some()
    }

    /// A patch as `diff` and git write one. What its hunks count tells its last line from a log that goes on after it.
    fn unified(&mut self) -> bool {
        let is_git = self.take(|line| line.starts_with("diff --git ")).is_some();
        let first = self.at;
        while is_git && self.take(is_header).is_some() {}
        if self.take(|line| line == "GIT binary patch").is_some() {
            return (0..2).take_while(|_| self.binary()).count() > 0;
        }
        let names = self.at;
        if self.take(|line| line.starts_with("--- ")).is_none() || self.take(|line| line.starts_with("+++ ")).is_none()
        {
            self.at = names;
            return is_git && names > first;
        }
        let hunks = self.at;
        while self.hunk() {}
        self.at > hunks
    }

    /// `@@ -1,3 +1,4 @@` and as many lines as that says.
    fn hunk(&mut self) -> bool {
        let start = self.at;
        let counts = |line: &str| {
            let (before, after) = line.strip_prefix("@@ -")?.split_once(" @@")?.0.split_once(" +")?;
            let count = |range: &str| range.split_once(',').map_or(Some(1), |(_, count)| count.parse::<usize>().ok());
            Some((count(before)?, count(after)?))
        };
        let Some((mut before, mut after)) = self.take(|line| counts(line).is_some()).and_then(counts) else {
            return false;
        };
        while before + after > 0 {
            let (is_old, is_new) = match self.take(|_| true).and_then(|line| line.chars().next()) {
                Some(' ') => (1, 1),
                Some('-') => (1, 0),
                Some('+') => (0, 1),
                _ => (usize::MAX, 0),
            };
            let (Some(old), Some(new)) = (before.checked_sub(is_old), after.checked_sub(is_new)) else {
                self.at = start;
                return false;
            };
            (before, after) = (old, new);
            self.take(|line| line == r"\ No newline at end of file");
        }
        true
    }

    /// The bytes of a file, one way: `literal 40`, their lines, and an empty one.
    fn binary(&mut self) -> bool {
        let start = self.at;
        let size = |line: &str| line.strip_prefix("literal ").or(line.strip_prefix("delta ")).is_some_and(is_number);
        // Each line has its length first, then five letters for four bytes.
        let is_data = |line: &str| line.starts_with(|c: char| c.is_ascii_alphabetic()) && line.len() % 5 == 1;
        if self.take(size).is_none() || self.take(is_data).is_none() {
            self.at = start;
            return false;
        }
        while self.take(is_data).is_some() {}
        self.take(str::is_empty);
        true
    }
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|digit| digit.is_ascii_digit())
}

/// What git writes between the name of a file and its changes.
fn is_header(line: &str) -> bool {
    let starts = [
        "index ",
        "old mode ",
        "new mode ",
        "new file mode ",
        "deleted file mode ",
        "similarity index ",
        "dissimilarity index ",
        "rename from ",
        "rename to ",
        "copy from ",
        "copy to ",
        "Binary files ",
    ];
    starts.iter().any(|start| line.starts_with(start))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(input: Value, output: &str) -> Tool {
        only(Tool { input, output: Some(output.into()), status: ToolStatus::Done, ..Tool::default() })
    }

    #[test]
    fn the_patches_of_a_log_are_taken_out_of_it() {
        let text = "--- a.ts\n+++ a.ts\n@@ -1 +1 @@\n-old\n+new";
        let git = "diff --git a/win.txt b/win.txt\nindex 1..2 100644\n--- a/win.txt\n+++ b/win.txt\n@@ -1,2 +1,2 @@\n-a\r\n-b\r\n+a\n+b";
        let moved = "diff --git a/a b/b\nsimilarity index 100%\nrename from a\nrename to b";
        let binary = "diff --git a/l b/l\nindex 1..2 100644\nGIT binary patch\nliteral 9\nQcmZQz;Nat8U~pjk00RI30RR91\n\nliteral 8\nPcmZQzWMXDvWn}~a0h9n@\n";
        let applied = "*** Begin Patch\n*** Add File: notes.txt\n+note\n*** End Patch";
        for patch in [text, git, moved, binary, applied] {
            assert_eq!(patches(&format!("before\n{patch}\n after\n")).as_deref(), Some(patch), "{patch}");
            assert_eq!(patches(patch).as_deref(), Some(patch.strip_suffix('\n').unwrap_or(patch)));
        }
        assert_eq!(patches(&format!("{text}\n{applied}\n")), Some(format!("{text}\n\n{applied}")));
        // A list, a cut patch, and one that never ends.
        for log in ["--- a list\n+++ of signs\n", "--- a\n+++ b\n@@ -1,3 +1 @@\n-one\n", "*** Begin Patch\nnot a patch"]
        {
            assert_eq!(patches(log), None, "{log}");
        }
    }

    #[test]
    fn a_call_keeps_only_what_it_changed() {
        let edit = call(json!({ "file_path": "a", "old_string": "x", "new_string": "y", "note": "z" }), "ok");
        let change =
            |old: &str, new: &str| Document::Diff { path: "a".into(), old_text: old.into(), new_text: new.into() };
        assert_eq!((edit.input, edit.output, edit.documents), (Value::Null, None, vec![change("x", "y")]));
        assert_eq!(call(json!({ "path": "a", "content": "y" }), "ok").documents, [change("", "y")]);
        let command = call(json!({ "command": "echo ok", "path": "a", "content": "no file" }), "ok");
        assert_eq!((command.input, command.documents), (Value::Null, vec![]));
        let changes = json!([{ "path": "a", "diff": "@@", "kind": "update" }, { "path": "b", "diff": "", "kind": { "type": "add" } }]);
        let codex = call(json!({ "changes": changes, "meta": "z" }), "");
        assert_eq!(codex.input, json!({ "changes": changes }));
        let running = only(Tool { output: Some("--- a\n+++ b\n@@ -1 +1 @@\n-a\n+b".into()), ..Tool::default() });
        assert_eq!(running.output, None);
    }
}
