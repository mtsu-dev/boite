//! The file pi keeps of a conversation: a line of JSON for the whole, then one for each entry, which names the one it
//! follows.

use super::models::Pair;
use crate::read::words;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::HashMap, path::Path};

/// The end of the name of the file of a conversation.
pub fn ending(id: &str) -> String {
    format!("_{id}.jsonl")
}

/// The entry that its last line holds: where to go on from.
pub fn entry(line: &str) -> Option<String> {
    let entry: Value = api::json::read(line).ok()?;
    let id = entry["id"].as_str().filter(|_| entry["type"] != "session")?;
    Some(id.into())
}

/// Another conversation that has all of `text` up to an entry, or `None` when the file is not whole. `about` is what
/// is said of it and not of the first: its name, its folder, when it began, and the file it comes from.
pub fn copy(text: &str, id: &str, entry: &str, about: Value) -> Option<String> {
    // pi may be writing the last line.
    let mut lines = text[..text.rfind('\n')?].lines();
    let mut header: Value = api::json::read(lines.next()?).ok()?;
    if header["type"] != "session" || header["id"] != id {
        return None;
    }
    let mut entries = HashMap::new();
    for line in lines {
        // pi passes over a line that makes no sense. Only a hole in what led here matters.
        let Ok(entry) = api::json::read::<Value>(line) else { continue };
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

/// What a conversation goes on with when nothing names a model: the one that answered last, or that it was given since.
#[derive(Debug, PartialEq)]
pub struct Resumed {
    pub model: Pair,
    /// The one it was on while another answered. Pi goes on with it as long as it passes prompts on to others.
    pub router: Option<Pair>,
}

/// An entry, or the first line, without what was said.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    #[serde(rename = "type")]
    kind: String,
    id: Option<String>,
    parent_id: Option<String>,
    cwd: Option<String>,
    provider: Option<String>,
    model_id: Option<String>,
    message: Option<Said>,
}

#[derive(Deserialize)]
struct Said {
    role: Option<String>,
    api: Option<String>,
    provider: Option<String>,
    model: Option<String>,
}

/// What pi goes on with in a folder, from an entry or from the last. `None` when it starts as a new conversation does.
pub fn resumed(text: &str, folder: &Path, entry: Option<&str>) -> Option<Resumed> {
    let (first, rest) = text.split_once('\n')?;
    let header: Entry = api::json::read(first).ok()?;
    let as_named = |path: &str| if cfg!(windows) { path.to_lowercase() } else { path.into() };
    // It takes no conversation of another folder. One that goes back to an entry is copied to this one first.
    let is_here = header.cwd.is_some_and(|cwd| as_named(&cwd) == as_named(&folder.to_string_lossy()));
    if header.kind != "session" || (!is_here && entry.is_none()) {
        return None;
    }
    let mut next = entry.map(String::from);
    let mut is_first = next.is_none();
    let (mut is_said, mut answered, mut given) = (false, None, None);
    // Each entry comes after the one it follows. Pi passes over a line that makes no sense.
    for entry in rest.lines().rev().filter_map(|line| api::json::read::<Entry>(line).ok()) {
        if entry.id.is_none() || (entry.id != next && !is_first) {
            continue;
        }
        (is_first, next) = (false, entry.parent_id);
        is_said |= entry.kind == "message";
        if entry.kind == "model_change" && given.is_none() {
            given = entry.provider.zip(entry.model_id).map(|(provider, id)| Pair { provider, id });
        } else if let Some(said) = entry.message.filter(|_| answered.is_none() && given.is_none()) {
            // Its own name is on what a router failed to pass on.
            let is_answer = said.role.as_deref() == Some("assistant") && said.api.as_deref() != Some("pi-virtual");
            let pair = said.provider.zip(said.model).filter(|_| is_answer);
            answered = pair.map(|(provider, id)| Pair { provider, id });
        }
        if next.is_none() || (is_said && given.is_some()) {
            break;
        }
    }
    let router = given.clone().filter(|given| answered.as_ref().is_some_and(|answered| answered != given));
    let model = answered.or(given).filter(|_| is_said)?;
    Some(Resumed { model, router })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversation_goes_on_with_the_model_it_was_left_on() {
        let change = |id: &str, after: &str, model: &str| {
            let model = format!(r#""provider":"a","modelId":"{model}""#);
            format!(r#"{{"type":"model_change","id":"{id}","parentId":"{after}",{model}}}"#)
        };
        let said = |id: &str, after: &str, said: Value| {
            format!(r#"{{"type":"message","id":"{id}","parentId":"{after}","message":{said}}}"#)
        };
        let answer = |model: &str| json!({ "role": "assistant", "provider": "a", "model": model, "content": [] });
        let lost = json!({ "role": "assistant", "api": "pi-virtual", "provider": "a", "model": "router" });
        let lines = [
            json!({ "type": "session", "id": "one", "cwd": "/here" }).to_string(),
            json!({ "type": "model_change", "id": "a", "parentId": null, "provider": "a", "modelId": "b" }).to_string(),
            said("b", "a", json!({ "role": "user" })),
            said("c", "b", answer("b")),
            change("d", "c", "router"),
            said("e", "d", answer("c")),
            said("f", "e", lost),
            said("g", "c", answer("elsewhere")),
            change("h", "e", "d"),
            "{\"id\":\"half".into(),
        ];
        let text = lines.join("\n");
        let pair = |id: &str| Pair { provider: "a".into(), id: id.into() };
        let on = |entry| resumed(&text, Path::new("/here"), entry);
        let only = |id| Some(Resumed { model: pair(id), router: None });
        assert_eq!((on(None), on(Some("c"))), (only("d"), only("b")));
        assert_eq!(on(Some("f")), Some(Resumed { model: pair("c"), router: Some(pair("router")) }));
        assert_eq!(on(Some("a")), None, "nothing was said yet");
        assert_eq!(resumed(&text, Path::new("/there"), None), None);
    }

    #[test]
    fn a_copy_has_what_led_to_an_entry() {
        let line = |id: &str, after: Value| json!({ "type": "message", "id": id, "parentId": after }).to_string();
        let lines = [
            json!({ "type": "session", "id": "one", "version": 3 }).to_string(),
            // pi may cut a text in the middle of a character.
            line("a", Value::Null).replace(r#""message""#, r#""message","text":"cut \ud83d""#),
            line("b", json!("a")),
            "nonsense".into(),
            line("c", json!("a")),
            line("d", json!("c")),
        ];
        let text = lines.join("\n") + "\n{\"id\":\"half";
        assert_eq!((entry(&lines[5]).as_deref(), entry(&lines[0])), (Some("d"), None));
        let copied = copy(&text, "one", "c", json!({ "id": "two" })).unwrap();
        let ids: Vec<Value> =
            copied.lines().map(|line| api::json::read::<Value>(line).unwrap()["id"].clone()).collect();
        assert_eq!(ids, ["two", "a", "c"]);
        let first: Value = serde_json::from_str(copied.lines().next().unwrap()).unwrap();
        assert_eq!(first, json!({ "type": "session", "id": "two", "version": 3 }));
        assert_eq!((copy(&text, "other", "c", json!({})), copy(&text, "one", "e", json!({}))), (None, None));
        let circle = [&lines[0], &line("a", json!("b")), &line("b", json!("a")), ""].map(String::from).join("\n");
        assert_eq!(copy(&circle, "one", "b", json!({})), None);
    }
}
