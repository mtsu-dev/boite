//! What a record is, in the words that `boite transcripts read --kinds` takes. Each agent files its
//! lines in its own way, and so does our journal.

use serde_json::Value;

/// All that a record is: what its writer calls it, and what whoever reads a pack asks for.
pub fn kinds(record: &Value) -> Vec<&str> {
    let body = &record["payload"];
    let mut kinds: Vec<&str> =
        [&record["k"], &record["type"], &body["type"]].into_iter().filter_map(Value::as_str).collect();
    match (record["k"].as_str(), record["type"].as_str()) {
        (Some("message"), _) => ours(record, &mut kinds),
        (None, Some("response_item")) => codex(body, &mut kinds),
        (None, Some("session_meta" | "world_state" | "turn_context")) => kinds.push("context"),
        (None, Some("compacted")) => kinds.push("summary"),
        (None, Some("event_msg")) => match body["type"].as_str() {
            Some("item_completed") => kinds.push("item"),
            Some("token_count") => kinds.push("usage"),
            _ => {}
        },
        (None, Some("attachment")) => kinds.push("context"),
        (None, Some(role @ ("user" | "assistant"))) => claude(role, &record["message"], &mut kinds),
        _ => {}
    }
    kinds
}

/// A message of our journal has the calls that were made in it, each with its result.
fn ours<'a>(record: &'a Value, kinds: &mut Vec<&'a str>) {
    let role = record["message"]["role"].as_str();
    let parts = record["parts"].as_array().map(Vec::as_slice).unwrap_or_default();
    for part in parts {
        match part["type"].as_str() {
            Some("tool") => kinds.extend(["call", "result"]),
            Some("thinking") => kinds.push("reasoning"),
            _ => kinds.extend(role),
        }
    }
    if parts.is_empty() {
        kinds.extend(role);
    }
}

/// Claude Code files a result as what the user said, and a call as what the assistant did.
fn claude<'a>(role: &'a str, message: &Value, kinds: &mut Vec<&'a str>) {
    if message["usage"].is_object() {
        kinds.push("usage");
    }
    let Some(parts) = message["content"].as_array().filter(|parts| !parts.is_empty()) else { return };
    kinds.retain(|kind| *kind != role);
    kinds.extend(parts.iter().map(|part| match part["type"].as_str() {
        Some("tool_use" | "server_tool_use") => "call",
        Some("tool_result") => "result",
        Some("thinking" | "redacted_thinking") => "reasoning",
        _ => role,
    }));
}

fn codex<'a>(body: &'a Value, kinds: &mut Vec<&'a str>) {
    match body["type"].as_str() {
        Some("message") => kinds.extend(body["role"].as_str().map(|role| match role {
            "developer" | "system" => "context",
            role => role,
        })),
        Some(kind) if kind.ends_with("_output") => kinds.push("result"),
        Some(kind) if kind.ends_with("_call") => kinds.push("call"),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Which of the words of the manual find this record.
    fn found(record: Value) -> Vec<&'static str> {
        let words = ["user", "assistant", "reasoning", "call", "result", "usage", "turn", "system", "context", "item"];
        words.into_iter().filter(|word| kinds(&record).contains(word)).collect()
    }

    #[test]
    fn a_line_of_claude_is_what_its_parts_are() {
        let line =
            |role: &str, content: Value| json!({ "type": role, "message": { "role": role, "content": content } });
        assert_eq!(found(line("user", json!("Do it"))), ["user"]);
        assert_eq!(found(line("user", json!([{ "type": "text", "text": "Do it" }]))), ["user"]);
        assert_eq!(found(line("user", json!([{ "type": "tool_result", "content": "done" }]))), ["result"]);
        assert_eq!(found(line("assistant", json!([{ "type": "thinking" }]))), ["reasoning"]);
        let mut both = line("assistant", json!([{ "type": "text" }, { "type": "tool_use", "name": "Bash" }]));
        assert_eq!(found(both.clone()), ["assistant", "call"]);
        both["message"]["usage"] = json!({ "input_tokens": 1 });
        assert_eq!(found(both), ["assistant", "call", "usage"]);
        assert_eq!(found(json!({ "type": "attachment" })), ["context"]);
        assert_eq!(found(json!({ "type": "system" })), ["system"]);
    }

    #[test]
    fn a_line_of_codex_is_what_its_payload_is() {
        let item = |payload: Value| found(json!({ "type": "response_item", "payload": payload }));
        assert_eq!(item(json!({ "type": "message", "role": "user" })), ["user"]);
        assert_eq!(item(json!({ "type": "message", "role": "assistant" })), ["assistant"]);
        assert_eq!(item(json!({ "type": "message", "role": "developer" })), ["context"]);
        assert_eq!(item(json!({ "type": "reasoning" })), ["reasoning"]);
        for call in ["function_call", "custom_tool_call", "local_shell_call"] {
            assert_eq!(item(json!({ "type": call })), ["call"]);
        }
        assert_eq!(item(json!({ "type": "function_call_output" })), ["result"]);
        let event = |kind: &str| found(json!({ "type": "event_msg", "payload": { "type": kind } }));
        assert_eq!((event("item_completed"), event("token_count")), (vec!["item"], vec!["usage"]));
        assert_eq!(found(json!({ "type": "turn_context", "payload": {} })), ["context"]);
    }

    #[test]
    fn a_line_of_ours_is_what_was_said_and_done() {
        let line =
            |role: &str, parts: Value| found(json!({ "k": "message", "message": { "role": role }, "parts": parts }));
        assert_eq!(line("user", json!([{ "type": "text" }])), ["user"]);
        assert_eq!(line("user", json!([])), ["user"]);
        assert_eq!(line("assistant", json!([{ "type": "tool" }])), ["call", "result"]);
        assert_eq!(line("assistant", json!([{ "type": "thinking" }, { "type": "text" }])), ["assistant", "reasoning"]);
        assert_eq!(found(json!({ "k": "turn", "turn": {} })), ["turn"]);
        // The Boite before this one wrote the kind down.
        assert_eq!(found(json!({ "k": "call", "t": 1 })), ["call"]);
    }
}
