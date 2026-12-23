//! What a call gave back: its text, its images, and what it changed in files.

use crate::read::{list, text, words};
use serde_json::{Value, json};
use std::path::Path;

/// As much of a file and of its change as is read to show what changed in it.
const LONGEST: usize = 64 * 1024;

/// Reads a file that is no longer than so many bytes.
pub type Read = fn(&Path, usize) -> Option<String>;

/// A change is told by its patch alone: what was there before is what is there now, with the patch taken back.
pub fn documents(content: &Value, metadata: &Value, cwd: &str, read: Read) -> Vec<Value> {
    let part = |part: &Value| {
        if part["type"] == "text" {
            return Some(said(words(&part["text"])));
        }
        let (mime, data) = part["uri"].as_str()?.strip_prefix("data:")?.split_once(";base64,")?;
        let image = json!({ "type": "image", "mimeType": mime, "data": data });
        mime.starts_with("image/").then(|| json!({ "type": "content", "content": image }))
    };
    let change = |file: &Value| {
        let (name, patch) = (words(&file["file"]), words(&file["patch"]));
        if name.is_empty() || patch.is_empty() || patch.len() > LONGEST {
            return None;
        }
        let path = Path::new(cwd).join(name);
        let new = if file["status"] == "deleted" { String::new() } else { read(&path, LONGEST)? };
        let old = if file["status"] == "added" { String::new() } else { before(&new, patch)? };
        let path = path.to_string_lossy();
        (old.len() + new.len() <= LONGEST)
            .then(|| json!({ "type": "diff", "path": path, "oldText": old, "newText": new }))
    };
    list(content).filter_map(part).chain(list(&metadata["files"]).filter_map(change)).collect()
}

pub fn said(text: &str) -> Value {
    json!({ "type": "content", "content": { "type": "text", "text": text } })
}

/// The text before a patch, from the one after it. `None` when the patch does not fit.
fn before(after: &str, patch: &str) -> Option<String> {
    let after: Vec<_> = after.split('\n').collect();
    let (mut old, mut at) = (vec![], 0);
    // Whether the last line of each side has no newline.
    let (mut old_is_bare, mut new_is_bare) = (false, false);
    let patch = patch.strip_suffix('\n').unwrap_or(patch);
    let mut lines = patch.split('\n').skip_while(|line| !line.starts_with("@@ ")).peekable();
    while let Some(header) = lines.next_if(|line| line.starts_with("@@ ")) {
        let (start, count) = place(header)?;
        // A side without lines is named by the line before it.
        let start = if count == 0 { start } else { start.checked_sub(1)? };
        old.extend(after.get(at..start)?);
        at = start;
        let mut last = ' ';
        while let Some(line) = lines.next_if(|line| line.is_empty() || line.starts_with(['-', '+', ' ', '\\'])) {
            let (kind, rest) = (line.chars().next().unwrap_or(' '), line.get(1..).unwrap_or_default());
            match kind {
                '-' => old.push(rest),
                '\\' => {
                    old_is_bare |= last != '+';
                    new_is_bare |= last != '-';
                }
                _ => {
                    if *after.get(at)? != rest {
                        return None;
                    }
                    at += 1;
                    if kind != '+' {
                        old.push(rest);
                    }
                }
            }
            last = kind;
        }
    }
    old.extend(after.get(at..)?);
    match (old_is_bare, new_is_bare) {
        (true, false) => drop(old.pop()),
        (false, true) => old.push(""),
        (true, true) | (false, false) => {}
    }
    Some(old.join("\n"))
}

/// Where the lines after a hunk are, and how many: `@@ -1,2 +3,4 @@`.
fn place(header: &str) -> Option<(usize, usize)> {
    let side = header.split_once(" +")?.1.split_whitespace().next()?;
    let (start, count) = side.split_once(',').unwrap_or((side, "1"));
    Some((start.parse().ok()?, count.parse().ok()?))
}

/// What a call failed with.
pub fn failure(error: &Value) -> Value {
    said(&text(&error["message"]))
}
