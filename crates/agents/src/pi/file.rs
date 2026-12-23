//! The file pi keeps of a conversation: a line of JSON for the whole, then one for each entry, which names the one it
//! follows.

use crate::read::words;
use serde_json::{Value, json};
use std::collections::HashMap;

/// The end of the name of the file of a conversation.
pub fn ending(id: &str) -> String {
    format!("_{id}.jsonl")
}

/// The entry that its last line holds: where to go on from.
pub fn entry(line: &str) -> Option<String> {
    let entry: Value = serde_json::from_str(line).ok()?;
    let id = entry["id"].as_str().filter(|_| entry["type"] != "session")?;
    Some(id.into())
}

/// Another conversation that has all of `text` up to an entry, or `None` when the file is not whole. `about` is what
/// is said of it and not of the first: its name, its folder, when it began, and the file it comes from.
pub fn copy(text: &str, id: &str, entry: &str, about: Value) -> Option<String> {
    // pi may be writing the last line.
    let mut lines = text[..text.rfind('\n')?].lines();
    let mut header: Value = serde_json::from_str(lines.next()?).ok()?;
    if header["type"] != "session" || header["id"] != id {
        return None;
    }
    let mut entries = HashMap::new();
    for line in lines {
        // pi passes over a line that makes no sense. Only a hole in what led here matters.
        let Ok(entry) = serde_json::from_str::<Value>(line) else { continue };
        if let Some(id) = entry["id"].as_str() {
            entries.insert(id.to_string(), (entry["parentId"].clone(), line));
        }
    }
    let mut chain = vec![];
    let mut next = json!(entry);
    while !next.is_null() {
        // Taken out, so that no circle goes on for ever.
        let (before, line) = entries.remove(words(&next))?;
        chain.push(line);
        next = before;
    }
    header.as_object_mut()?.extend(about.as_object()?.clone());
    let whole = [header.to_string()].into_iter().chain(chain.into_iter().rev().map(String::from));
    Some(whole.map(|line| line + "\n").collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_has_what_led_to_an_entry() {
        let line = |id: &str, after: Value| json!({ "type": "message", "id": id, "parentId": after }).to_string();
        let lines = [
            json!({ "type": "session", "id": "one", "version": 3 }).to_string(),
            line("a", Value::Null),
            line("b", json!("a")),
            "nonsense".into(),
            line("c", json!("a")),
            line("d", json!("c")),
        ];
        let text = lines.join("\n") + "\n{\"id\":\"half";
        assert_eq!((entry(&lines[5]).as_deref(), entry(&lines[0])), (Some("d"), None));
        let copied = copy(&text, "one", "c", json!({ "id": "two" })).unwrap();
        let ids: Vec<Value> =
            copied.lines().map(|line| serde_json::from_str::<Value>(line).unwrap()["id"].clone()).collect();
        assert_eq!(ids, ["two", "a", "c"]);
        let first: Value = serde_json::from_str(copied.lines().next().unwrap()).unwrap();
        assert_eq!(first, json!({ "type": "session", "id": "two", "version": 3 }));
        assert_eq!((copy(&text, "other", "c", json!({})), copy(&text, "one", "e", json!({}))), (None, None));
        let circle = [&lines[0], &line("a", json!("b")), &line("b", json!("a")), ""].map(String::from).join("\n");
        assert_eq!(copy(&circle, "one", "b", json!({})), None);
    }
}
