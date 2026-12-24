//! What was said in a conversation after a copy of it was taken, for the end of that copy once it is compacted.
//!
//! Both are [files](super::past). The records after the one where the copy was taken go with it as they are, calls and
//! results whole, and Claude Code reads them as its own. Only what their requests read counts no more: that was with all
//! there was before, and the program would take the copy for as full and compact it at once. What is not as expected goes
//! nowhere: a record that does not lead to the last one, a call without its result.

use crate::read::{list, words};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};

/// The records a conversation is made of. The others are about its file.
const KINDS: [&str; 4] = ["user", "assistant", "attachment", "system"];

/// What to add at the end of the file `into` of the session `id`, for it to have what `source` has after the record
/// `entry`. That is nothing when it has it already, and `None` when it cannot.
pub fn since(source: &str, entry: &str, into: &str, id: &str) -> Option<String> {
    let mut tail = after(source, entry).filter(|tail| is_whole(tail))?;
    let there = records(into);
    if tail.first().is_none_or(|first| there.iter().any(|record| record["uuid"] == first["uuid"])) {
        return Some(String::new());
    }
    let mut parent = there.iter().rfind(|record| is_own(record))?["uuid"].clone();
    let mut added = String::from(if into.is_empty() || into.ends_with('\n') { "" } else { "\n" });
    for record in &mut tail {
        (record["parentUuid"], record["sessionId"]) = (parent, id.into());
        parent = record["uuid"].clone();
        if let Some(usage) = record.pointer_mut("/message/usage") {
            nothing(usage);
        }
        added += &format!("{record}\n");
    }
    Some(added)
}

/// The records after `entry` up to the last one, if that one leads there.
fn after(source: &str, entry: &str) -> Option<Vec<Value>> {
    // A long conversation is mostly before it, and that is not read.
    let at = source.find(&format!(r#""uuid":"{entry}""#))?;
    let records = records(&source[source[..at].rfind('\n').map_or(0, |end| end + 1)..]);
    let places: HashMap<_, _> = records.iter().enumerate().map(|(at, record)| (words(&record["uuid"]), at)).collect();
    let (mut at, mut path) = (records.iter().rposition(is_own)?, vec![]);
    while records[at]["uuid"] != entry {
        path.push(at);
        at = *places.get(words(&records[at]["parentUuid"])).filter(|_| path.len() < records.len())?;
    }
    let tail = path.into_iter().rev().map(|at| records[at].clone());
    // What ended the turn there, a hook or Boite, said so to the one that goes on without it.
    let mut tail =
        tail.filter(|record| record["attachment"]["type"] != "hook_stopped_continuation").collect::<Vec<_>>();
    tail.pop_if(|last| said(last).starts_with("[Request interrupted by user"));
    Some(tail)
}

/// Every number of it becomes 0.
fn nothing(usage: &mut Value) {
    match usage {
        Value::Number(count) => *count = 0.into(),
        Value::Array(all) => all.iter_mut().for_each(nothing),
        Value::Object(all) => all.values_mut().for_each(nothing),
        _ => {}
    }
}

fn said(record: &Value) -> &str {
    let content = &record["message"]["content"];
    content.as_str().unwrap_or(words(&content[0]["text"]))
}

/// Whether it belongs to the conversation, and not to an agent that works for it.
fn is_own(record: &Value) -> bool {
    record["isSidechain"] != true
}

/// Whether each call has its result, and each result its call.
fn is_whole(tail: &[Value]) -> bool {
    let named = |kind: &str, name: &str| -> BTreeSet<String> {
        let blocks = tail.iter().flat_map(|record| list(&record["message"]["content"]));
        blocks.filter(|block| block["type"] == kind).map(|block| words(&block[name]).into()).collect()
    };
    named("tool_use", "id") == named("tool_result", "tool_use_id")
}

fn records(text: &str) -> Vec<Value> {
    let records = text.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok());
    records.filter(|record| KINDS.contains(&words(&record["type"])) && record["uuid"].is_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn entry(uuid: &str, parent: Option<&str>, kind: &str, more: Value) -> Value {
        let mut entry = json!({ "type": kind, "uuid": uuid, "parentUuid": parent, "sessionId": "source" });
        entry.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        entry
    }

    fn said(role: &str, content: Value) -> Value {
        json!({ "message": { "role": role, "content": content } })
    }

    fn call(uuid: &str, parent: &str, id: &str) -> Value {
        entry(uuid, Some(parent), "assistant", said("assistant", json!([{ "type": "tool_use", "id": id }])))
    }

    fn result(uuid: &str, parent: &str, id: &str) -> Value {
        entry(uuid, Some(parent), "user", said("user", json!([{ "type": "tool_result", "tool_use_id": id }])))
    }

    /// As the program writes it: with what is about the file in between, an agent beside, and the word of a hook.
    fn source() -> Vec<Value> {
        let mut beside = call("s1", "a2", "elsewhere");
        beside["isSidechain"] = true.into();
        vec![
            json!({ "type": "custom-title", "customTitle": "work" }),
            entry("u1", None, "user", said("user", "work".into())),
            call("a1", "u1", "one"),
            result("r1", "a1", "one"),
            json!({ "type": "api-request", "id": "req" }),
            entry("h1", Some("r1"), "attachment", json!({ "attachment": { "type": "hook_success" } })),
            call("a2", "h1", "two"),
            beside,
            result("r2", "a2", "two"),
            entry("stop", Some("r2"), "attachment", json!({ "attachment": { "type": "hook_stopped_continuation" } })),
            entry(
                "cut",
                Some("stop"),
                "user",
                said("user", json!([{ "type": "text", "text": "[Request interrupted by user]" }])),
            ),
        ]
    }

    /// The copy, whose summary begins another chain.
    fn copy() -> Vec<Value> {
        vec![
            entry("c1", None, "user", json!({})),
            entry("c2", None, "system", json!({ "subtype": "compact_boundary", "logicalParentUuid": "c1" })),
            entry("c3", Some("c2"), "user", json!({ "isCompactSummary": true })),
            json!({ "type": "last-prompt", "leafUuid": "c3" }),
        ]
    }

    fn file(records: &[Value]) -> String {
        records.iter().map(|record| format!("{record}\n")).collect()
    }

    #[test]
    fn what_came_after_a_copy_goes_on_from_its_end() {
        let copy = file(&copy());
        let added = since(&file(&source()), "r1", &copy, "copy").unwrap();
        let lines: Vec<Value> = added.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        let chain = lines.iter().map(|line| ["uuid", "parentUuid", "sessionId"].map(|name| words(&line[name])));
        assert_eq!(chain.collect::<Vec<_>>(), [["h1", "c3", "copy"], ["a2", "h1", "copy"], ["r2", "a2", "copy"]]);
        assert_eq!(lines[1]["message"], source()[6]["message"]);
        assert_eq!(since(&file(&source()), "r1", &(copy.clone() + &added), "copy").as_deref(), Some(""), "only once");
        let open = since(&file(&source()), "r1", copy.trim_end(), "copy").unwrap();
        assert_eq!(open, format!("\n{added}"));
        assert_eq!(since(&file(&source()[..4]), "r1", &copy, "copy").as_deref(), Some(""), "nothing came");
    }

    #[test]
    fn what_came_after_a_copy_does_not_fill_it_as_before() {
        let mut source = source();
        let usage = json!({ "input_tokens": 9, "cache_read_input_tokens": 81_000, "service_tier": "standard",
            "cache_creation": { "ephemeral_5m_input_tokens": 7 }, "iterations": [{ "input_tokens": 9 }] });
        source[6]["message"]["usage"] = usage;
        let added = since(&file(&source), "r1", &file(&copy()), "copy").unwrap();
        let record: Value = serde_json::from_str(added.lines().nth(1).unwrap()).unwrap();
        let none = json!({ "input_tokens": 0, "cache_read_input_tokens": 0, "service_tier": "standard",
            "cache_creation": { "ephemeral_5m_input_tokens": 0 }, "iterations": [{ "input_tokens": 0 }] });
        assert_eq!(record["message"]["usage"], none);
        assert!(!added.lines().any(|line| line.contains(r#""message":null"#)), "nothing else changes: {added}");
    }

    #[test]
    fn what_is_not_whole_goes_nowhere() {
        let copy = file(&copy());
        let cannot = |source: &[Value], entry| assert_eq!(since(&file(source), entry, &copy, "copy"), None);
        // It ended before the result of its call was written.
        cannot(&source()[..7], "r1");
        cannot(&source(), "nowhere");
        // It was compacted since, which began another chain.
        let mut compacted = source()[..4].to_vec();
        compacted.push(entry("b", None, "system", json!({ "subtype": "compact_boundary" })));
        compacted.push(entry("after", Some("b"), "user", said("user", "x".into())));
        cannot(&compacted, "r1");
        // It leads nowhere but to itself.
        cannot(
            &[source()[3].clone(), entry("x", Some("y"), "user", json!({})), entry("y", Some("x"), "user", json!({}))],
            "r1",
        );
        assert_eq!(since(&file(&source()), "r1", "", "copy"), None, "there is no copy");
    }
}
