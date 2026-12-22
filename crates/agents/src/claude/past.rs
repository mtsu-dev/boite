//! The file Claude Code keeps of a conversation: `projects/<folder>/<session>.jsonl`, a record a line.
//!
//! It writes much of its own under the name of the person: the body of a skill, what a command printed, the summary of
//! a compaction. None of that is a prompt. A command is one, as the person typed it.

use super::stream::{diffs, output, string, text};
use crate::past::{Exchange, Past, Reader, image};
use api::messages::{Attachment, Part, Thinking, Tool, ToolStatus};
use serde_json::Value;

/// How a record begins that the program wrote.
const ITS_OWN: [&str; 7] = [
    "<task-notification>",
    "<local-command-stdout>",
    "<local-command-stderr>",
    "<local-command-caveat>",
    "<bash-stdout>",
    "<bash-stderr>",
    "[Request interrupted by user",
];

/// The model of an answer that the program wrote.
const NO_MODEL: &str = "<synthetic>";

#[derive(Default)]
pub struct File {
    /// The message whose blocks come, a record each.
    message: String,
}

impl Reader for File {
    fn line(&mut self, line: &Value, past: &mut Past) {
        let title = string(&line["aiTitle"]).or_else(|| string(&line["summary"])).filter(|title| !title.is_empty());
        match text(&line["type"]) {
            "ai-title" | "summary" => past.title = title.or(past.title.take()),
            _ if line["isSidechain"] == true => {}
            "user" => user(line, past),
            "assistant" => self.answer(line, past),
            _ => {}
        }
    }
}

impl File {
    fn answer(&mut self, line: &Value, past: &mut Past) {
        let (message, at) = (&line["message"], text(&line["timestamp"]));
        if message["model"] == NO_MODEL {
            // After an interruption it only says that nobody asked for anything.
            if line["isApiErrorMessage"] == true {
                let message = output(&message["content"], &mut vec![]);
                past.add(Part::Error { message }, None, at);
            }
            return;
        }
        past.model = string(&message["model"]).or(past.model.take());
        for block in message["content"].as_array().into_iter().flatten() {
            let Some(part) = part(block) else { continue };
            let same = self.message == text(&message["id"]);
            past.add(part, same.then_some(""), at);
            self.message = text(&message["id"]).into();
        }
    }
}

fn part(block: &Value) -> Option<Part> {
    let filled = |value: &Value| string(value).filter(|text| !text.trim().is_empty());
    match text(&block["type"]) {
        "text" => string(&block["text"]).filter(|text| !text.is_empty()).map(Part::from),
        "thinking" => filled(&block["thinking"]).map(|text| Part::Thinking(Thinking { text, ..Thinking::default() })),
        "tool_use" => {
            let (name, input) = (text(&block["name"]).to_string(), block["input"].clone());
            let (tool_id, documents) = (text(&block["id"]).into(), diffs(&name, &input));
            Some(Part::Tool(Tool { tool_id, name, input, documents, ..Tool::default() }))
        }
        _ => None,
    }
}

/// A prompt, or what calls gave back.
fn user(line: &Value, past: &mut Past) {
    let (content, at) = (&line["message"]["content"], text(&line["timestamp"]));
    let blocks = || content.as_array().into_iter().flatten();
    for block in blocks().filter(|block| block["type"] == "tool_result") {
        let Some(tool) = past.call(text(&block["tool_use_id"]), at) else { continue };
        tool.status = if block["is_error"] == true { ToolStatus::Error } else { ToolStatus::Done };
        tool.output = Some(output(&block["content"], &mut tool.documents));
    }
    let is_result = blocks().any(|block| block["type"] == "tool_result");
    if is_result || line["isMeta"] == true || line["isCompactSummary"] == true {
        return;
    }
    let said: Vec<_> = blocks().map(|block| text(&block["text"])).filter(|text| !text.is_empty()).collect();
    let images: Vec<_> = blocks().filter_map(picture).collect();
    let Some((prompt, is_command)) = typed(content.as_str().unwrap_or(&said.join("\n"))) else { return };
    if prompt.is_empty() && images.is_empty() {
        return;
    }
    if past.exchanges.is_empty() {
        past.cwd = string(&line["cwd"]);
    }
    let (asked_at, ended_at) = (at.into(), at.into());
    past.exchanges.push(Exchange { prompt, is_command, images, asked_at, ended_at, ..Exchange::default() });
}

fn picture(block: &Value) -> Option<Attachment> {
    let source = &block["source"];
    let is_image = block["type"] == "image" && source["type"] == "base64";
    is_image.then(|| image(text(&source["media_type"]), text(&source["data"])))
}

/// What a person typed, and whether it is a command. `None` for what the program wrote.
fn typed(said: &str) -> Option<(String, bool)> {
    let trimmed = said.trim();
    if ITS_OWN.iter().any(|start| trimmed.starts_with(start)) {
        return None;
    }
    // Up to the last end of a tag: an argument may hold one.
    let inside = |tag: &str| {
        let (_, after) = trimmed.split_once(&format!("<{tag}>"))?;
        Some(after.rsplit_once(&format!("</{tag}>"))?.0.trim())
    };
    if let Some(command) = inside("bash-input").filter(|_| trimmed.starts_with("<bash-input>")) {
        return Some((format!("!{command}"), true));
    }
    let is_command = trimmed.starts_with("<command-name>") || trimmed.starts_with("<command-message>");
    if let Some(name) = inside("command-name").filter(|name| is_command && !name.is_empty()) {
        let (name, args) = (name.trim_start_matches('/'), inside("command-args").unwrap_or_default());
        return Some((format!("/{name} {args}").trim_end().into(), true));
    }
    Some((said.into(), false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(lines: impl IntoIterator<Item = Value>) -> Past {
        let (mut file, mut past) = (File::default(), Past::default());
        for (second, mut line) in lines.into_iter().enumerate() {
            line["timestamp"] = format!("2026-09-10T08:00:{second:02}.000Z").into();
            file.line(&line, &mut past);
        }
        past.close();
        past
    }

    fn says(content: Value) -> Value {
        json!({ "type": "user", "cwd": "/here", "message": { "content": content } })
    }

    fn answers(id: &str, block: Value) -> Value {
        json!({ "type": "assistant", "message": { "id": id, "model": "claude-sonnet-5", "content": [block] } })
    }

    fn text(text: &str) -> Value {
        json!({ "type": "text", "text": text })
    }

    #[test]
    fn a_conversation_with_its_calls() {
        let result = |id: &str, more: Value| {
            let mut block = json!({ "type": "tool_result", "tool_use_id": id, "content": [text("a.md")] });
            block.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            says(json!([block]))
        };
        let call = |id: &str, name: &str, input: Value| {
            answers("1", json!({ "type": "tool_use", "id": id, "name": name, "input": input }))
        };
        let mut aside = says(json!("Explore"));
        aside["isSidechain"] = true.into();
        let past = read([
            json!({ "type": "summary", "summary": "An old title" }),
            says(json!("List the files")),
            answers("1", json!({ "type": "thinking", "thinking": "A listing." })),
            call("t1", "Bash", json!({ "command": "ls" })),
            call("t2", "Edit", json!({ "file_path": "a.md", "old_string": "a", "new_string": "b" })),
            call("t3", "Bash", json!({ "command": "sleep 9" })),
            result("t1", json!({})),
            result("t2", json!({ "is_error": true })),
            aside,
            answers("2", text("Two ")),
            answers("2", text("files.")),
            answers("3", text("Done.")),
            says(
                json!([text("What is this?"), { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "AAAA" } }]),
            ),
            json!({ "type": "ai-title", "aiTitle": "Listing" }),
        ]);
        let about = (past.cwd.as_deref(), past.title.as_deref(), past.model.as_deref(), past.subject());
        assert_eq!(about, (Some("/here"), Some("Listing"), Some("claude-sonnet-5"), Some("List the files")));
        let [first, second] = &past.exchanges[..] else { panic!("{:?}", past.exchanges) };
        assert_eq!((&*first.asked_at, &*first.ended_at), ("2026-09-10T08:00:01.000Z", "2026-09-10T08:00:11.000Z"));
        let shown = json!(first.parts);
        let brief: Vec<_> =
            shown.as_array().unwrap().iter().map(|part| (&part["text"], &part["status"], &part["output"])).collect();
        let none = &Value::Null;
        let lost = json!("no result in the transcript");
        assert_eq!(
            brief,
            [
                (&json!("A listing."), none, none),
                (none, &json!("done"), &json!("a.md")),
                (none, &json!("error"), &json!("a.md")),
                (none, &json!("error"), &lost),
                (&json!("Two files."), none, none),
                (&json!("Done."), none, none),
            ]
        );
        assert_eq!(shown[2]["documents"][0]["newText"], "b");
        assert_eq!((&*second.prompt, &*second.images[0].data, &second.answered_at), ("What is this?", "AAAA", &None));
    }

    #[test]
    fn what_a_person_typed() {
        let command = |name: &str, args: &str| {
            format!(
                "<command-message>x</command-message>\n<command-name>{name}</command-name>\n<command-args>{args}</command-args>"
            )
        };
        let cases = [
            ("Fix <b>it</b>".into(), Some(("Fix <b>it</b>", false))),
            ("<bash-input>git status</bash-input>".into(), Some(("!git status", true))),
            (command("/model", ""), Some(("/model", true))),
            (command("review", "the </command-args> tag"), Some(("/review the </command-args> tag", true))),
            ("<local-command-stdout>Set model</local-command-stdout>".into(), None),
            ("<task-notification>\n<status>completed</status>".into(), None),
            ("[Request interrupted by user for tool use]\n".into(), None),
        ];
        for (said, expected) in cases {
            assert_eq!(typed(&said), expected.map(|(text, is_command)| (text.into(), is_command)), "{said}");
        }
    }

    #[test]
    fn commands_alone_are_no_conversation() {
        let command = || says(json!("<command-name>/compact</command-name>"));
        let wrote = |is_error: bool| {
            let mut line = answers("4", text("API Error: 529"));
            (line["message"]["model"], line["isApiErrorMessage"]) = (NO_MODEL.into(), is_error.into());
            line
        };
        assert_eq!(read([command()]).subject(), None);
        assert_eq!(read([command(), wrote(true)]).subject(), None, "the program answered, not the agent");
        assert_eq!(read([command(), answers("1", text("Done."))]).subject(), Some("/compact"));
        assert_eq!(read([command(), says(json!("Go on"))]).subject(), Some("Go on"));
        let past = read([says(json!("Go on")), wrote(false), wrote(true)]);
        assert_eq!(json!(past.exchanges[0].parts), json!([{ "type": "error", "message": "API Error: 529" }]));
        let mut summary = says(json!("This session is being continued"));
        summary["isCompactSummary"] = true.into();
        assert!(read([summary]).exchanges.is_empty());
    }
}
