//! The file Codex keeps of a conversation: `sessions/<year>/<month>/<day>/rollout-<time>-<session>.jsonl`.
//!
//! What it shows on its screen is an `event_msg`, in one of two dialects: whole items since 0.165, and before that a
//! kind of event for each thing said, with the calls as `response_item`s. One file may hold both, some versions wrote
//! every line in the two, and each turn is read in the dialect of its prompt. A `response_item` is never read as a
//! prompt: what the program adds on its own has the same looks.

use super::items::card;
use crate::{
    past::{Exchange, Past, Reader, image},
    read::{list, string, text},
};
use api::messages::{Attachment, Part, Thinking, Tool, ToolStatus};
use serde_json::{Value, json};

#[derive(Default)]
pub struct File {
    /// The dialect of this turn: whole items, or events.
    in_items: bool,
}

impl Reader for File {
    fn line(&mut self, line: &Value, past: &mut Past) {
        let (body, at) = (&line["payload"], text(&line["timestamp"]));
        match (text(&line["type"]).as_str(), text(&body["type"]).as_str()) {
            ("session_meta", _) if past.id.is_none() => {
                past.id = string(&body["id"]);
                past.cwd = body["cwd"].as_str().map(|cwd| cwd.trim_start_matches(r"\\?\").into());
                past.is_subagent = !(body["source"].is_string() || body["source"].is_null());
                past.parent = string(&body["source"]["subagent"]["thread_spawn"]["parent_thread_id"]);
            }
            ("turn_context", _) => past.model = string(&body["model"]).or(past.model.take()),
            ("event_msg", "item_completed") => self.item(&body["item"], past, &at),
            ("event_msg", "user_message") => {
                let images = list(&body["images"]).filter_map(picture).collect();
                self.asked(false, text(&body["message"]), images, past, &at);
            }
            _ if self.in_items => {}
            ("event_msg", "agent_message") => say(text(&body["message"]), past, &at),
            ("event_msg", "agent_reasoning") => think(text(&body["text"]), past, &at),
            ("response_item", kind) => call(kind, body, past, &at),
            _ => {}
        }
    }
}

impl File {
    fn asked(&mut self, in_items: bool, prompt: String, images: Vec<Attachment>, past: &mut Past, at: &str) {
        // The same prompt in the other dialect, before anything came of it.
        let again = |last: &Exchange| in_items != self.in_items && last.parts.is_empty() && last.prompt == prompt;
        if (prompt.is_empty() && images.is_empty()) || past.exchanges.last().is_some_and(again) {
            return;
        }
        self.in_items = in_items;
        let (asked_at, ended_at) = (at.into(), at.into());
        past.exchanges.push(Exchange { prompt, images, asked_at, ended_at, ..Exchange::default() });
    }

    fn item(&mut self, item: &Value, past: &mut Past, at: &str) {
        let blocks = || list(&item["content"]);
        let texts = |texts: &Value| {
            let texts = list(texts).filter_map(Value::as_str);
            texts.collect::<Vec<_>>().join("\n\n")
        };
        let kind = text(&item["type"]);
        if kind == "UserMessage" {
            let said: Vec<_> = blocks().filter_map(|block| block["text"].as_str()).collect();
            let url = |block: &Value| picture(&block["image_url"]).or_else(|| picture(&block["url"]));
            return self.asked(true, said.join("\n"), blocks().filter_map(url).collect(), past, at);
        }
        match kind.as_str() {
            _ if !self.in_items => {}
            "AgentMessage" => say(blocks().filter_map(|block| block["text"].as_str()).collect(), past, at),
            "Reasoning" => {
                let summary = texts(&item["summary_text"]);
                think(if summary.is_empty() { texts(&item["raw_content"]) } else { summary }, past, at);
            }
            _ => {
                if let Some(tool) = card(&live(item), true) {
                    past.add(Part::Tool(tool), None, at);
                }
            }
        }
    }
}

/// An item of the file as the app server tells it. The two differ in their spelling.
fn live(item: &Value) -> Value {
    let changes = item["changes"].as_object().into_iter().flatten().map(|(path, change)| {
        let diff = [&change["unified_diff"], &change["content"]].into_iter().find_map(Value::as_str);
        let kind = json!({ "type": change["type"], "move_path": change["move_path"] });
        json!({ "path": path, "kind": kind, "diff": diff.unwrap_or_default() })
    });
    json!({
        "type": match text(&item["type"]).as_str() {
            "CommandExecution" => "commandExecution",
            "FileChange" => "fileChange",
            "McpToolCall" => "mcpToolCall",
            _ => "",
        },
        "id": item["id"],
        // One that is not over in the file never will be.
        "status": item["status"].as_str().filter(|status| matches!(*status, "completed" | "declined")).unwrap_or("failed"),
        "command": command(&item["command"]),
        "cwd": item["cwd"],
        "aggregatedOutput": item["aggregated_output"],
        "exitCode": item["exit_code"],
        "changes": changes.collect::<Vec<_>>(),
        "tool": item["tool"],
        "arguments": item["arguments"],
        "error": item["error"],
        "result": item["result"],
    })
}

/// `["bash", "-lc", "ls"]` says `ls`.
fn command(words: &Value) -> String {
    let Some(words) = words.as_array() else { return text(words) };
    let words: Vec<_> = words.iter().filter_map(Value::as_str).collect();
    match words[..] {
        [_, "-lc" | "-c", script] => script.into(),
        _ => words.join(" "),
    }
}

/// A call of the older dialect, or what it gave back.
fn call(kind: &str, body: &Value, past: &mut Past, at: &str) {
    let tool_id = text(&body["call_id"]);
    let (name, input) = match kind {
        "function_call" => (text(&body["name"]), parsed(&body["arguments"])),
        "custom_tool_call" => (text(&body["name"]), body["input"].clone()),
        "local_shell_call" => ("Bash".into(), json!({ "command": command(&body["action"]["command"]) })),
        "function_call_output" | "custom_tool_call_output" | "local_shell_call_output" => {
            if let Some(tool) = past.call(&tool_id, at) {
                (tool.status, tool.output) = (ToolStatus::Done, Some(given(&body["output"])));
            }
            return;
        }
        _ => return,
    };
    past.add(Part::Tool(Tool { tool_id, name, input, ..Tool::default() }), None, at);
}

/// JSON in a string, or the string when it holds none.
fn parsed(arguments: &Value) -> Value {
    arguments.as_str().and_then(|text| api::json::read(text).ok()).unwrap_or_else(|| arguments.clone())
}

fn given(output: &Value) -> String {
    match output {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks.iter().map(|block| text(&block["text"])).collect::<Vec<_>>().join("\n"),
        other => other["content"].as_str().map_or_else(|| other.to_string(), Into::into),
    }
}

/// Two messages in a row are two paragraphs, as in a turn that is followed.
fn say(message: String, past: &mut Past, at: &str) {
    if !message.is_empty() {
        past.add(message.into(), Some("\n\n"), at);
    }
}

fn think(text: String, past: &mut Past, at: &str) {
    if !text.trim().is_empty() {
        past.add(Part::Thinking(Thinking { text, ..Thinking::default() }), None, at);
    }
}

/// An image written in its own address. A link is not followed.
fn picture(url: &Value) -> Option<Attachment> {
    let (mime_type, data) = url.as_str()?.strip_prefix("data:")?.split_once(";base64,")?;
    Some(image(mime_type, data))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(lines: impl IntoIterator<Item = (&'static str, Value)>) -> Past {
        let (mut file, mut past) = (File::default(), Past::default());
        for (second, (kind, body)) in lines.into_iter().enumerate() {
            let at = format!("2026-09-10T08:00:{second:02}.000Z");
            file.line(&json!({ "timestamp": at, "type": kind, "payload": body }), &mut past);
        }
        past.close();
        past
    }

    fn item(item: Value) -> (&'static str, Value) {
        ("event_msg", json!({ "type": "item_completed", "item": item }))
    }

    fn asks(prompt: &str) -> (&'static str, Value) {
        item(json!({ "type": "UserMessage", "content": [{ "type": "text", "text": prompt }] }))
    }

    fn event(kind: &str, field: &str, text: &str) -> (&'static str, Value) {
        ("event_msg", json!({ "type": kind, field: text }))
    }

    /// The text of each part, or its call with what came of it.
    fn brief(exchange: &Exchange) -> Vec<Value> {
        let brief = |part: &Part| match part {
            Part::Tool(tool) => json!([tool.name, tool.input, tool.output, tool.status]),
            part => json!(part)["text"].clone(),
        };
        exchange.parts.iter().map(brief).collect()
    }

    #[test]
    fn whole_items() {
        let past = read([
            ("session_meta", json!({ "id": "s1", "cwd": r"\\?\C:\here", "source": "cli" })),
            (
                "response_item",
                json!({ "type": "message", "role": "user", "content": [{ "text": "<environment_context>" }] }),
            ),
            ("turn_context", json!({ "model": "gpt-5.5" })),
            asks("List the files"),
            event("user_message", "message", "List the files"),
            item(json!({ "type": "Reasoning", "summary_text": ["One.", "Two."], "raw_content": [] })),
            item(
                json!({ "type": "CommandExecution", "id": "c1", "command": ["/bin/bash", "-lc", "ls"], "cwd": "/here",
                "aggregated_output": "a.md", "exit_code": 0, "status": "completed" }),
            ),
            ("response_item", json!({ "type": "custom_tool_call", "call_id": "c1", "name": "exec", "input": "ls" })),
            item(json!({ "type": "FileChange", "id": "p1", "status": "declined",
                "changes": { "a.md": { "type": "update", "unified_diff": "@@ -1 +1 @@\n-a\n+b\n" } } })),
            item(
                json!({ "type": "McpToolCall", "id": "x1", "tool": "search", "status": "failed", "arguments": { "query": "a" },
                "error": { "message": "no index" } }),
            ),
            item(json!({ "type": "AgentMessage", "content": [{ "text": "One file." }] })),
            event("agent_message", "message", "One file."),
            item(json!({ "type": "AgentMessage", "content": [{ "text": "Hello." }] })),
        ]);
        let about = (past.id.as_deref(), past.cwd.as_deref(), past.model.as_deref(), past.is_subagent);
        assert_eq!(about, (Some("s1"), Some(r"C:\here"), Some("gpt-5.5"), false));
        let [exchange] = &past.exchanges[..] else { panic!("{:?}", past.exchanges) };
        let changes = json!([{ "path": "a.md", "kind": { "type": "update", "move_path": null }, "diff": "@@ -1 +1 @@\n-a\n+b\n" }]);
        assert_eq!(
            brief(exchange),
            [
                json!("One.\n\nTwo."),
                json!(["Bash", { "command": "ls", "cwd": "/here" }, "a.md", "done"]),
                json!(["ApplyPatch", { "changes": changes }, null, "denied"]),
                json!(["search", { "query": "a" }, "no index", "error"]),
                json!("One file.\n\nHello."),
            ]
        );
    }

    #[test]
    fn events_then_items() {
        let past = read([
            ("session_meta", json!({ "id": "s1", "cwd": "/here", "source": { "subagent": {} } })),
            event("user_message", "message", "Count"),
            event("agent_reasoning", "text", "Counting."),
            (
                "response_item",
                json!({ "type": "function_call", "call_id": "1", "name": "shell", "arguments": r#"{"command":["ls"]}"# }),
            ),
            (
                "response_item",
                json!({ "type": "function_call_output", "call_id": "1", "output": [{ "text": "a" }, { "text": "b" }] }),
            ),
            (
                "response_item",
                json!({ "type": "local_shell_call", "call_id": "2", "action": { "command": ["sleep", "9"] } }),
            ),
            event("agent_message", "message", "Two."),
            asks("Count again"),
            event("agent_message", "message", "not in this dialect"),
            item(json!({ "type": "AgentMessage", "content": [{ "text": "Three." }] })),
            asks("Count again"),
        ]);
        assert!(past.is_subagent);
        let said: Vec<_> = past.exchanges.iter().map(|exchange| (&*exchange.prompt, brief(exchange))).collect();
        let calls = [
            json!("Counting."),
            json!(["shell", { "command": ["ls"] }, "a\nb", "done"]),
            json!(["Bash", { "command": "sleep 9" }, "no result in the transcript", "error"]),
            json!("Two."),
        ];
        let expected = [("Count", calls.to_vec()), ("Count again", vec![json!("Three.")]), ("Count again", vec![])];
        assert_eq!(said, expected);
    }
}
