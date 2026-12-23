//! What the test agent shows: its calls, its steps and its own commands.

use super::Output;
use api::{
    messages::{Document, Tool},
    threads::{Command, Task, TaskStatus},
};
use serde_json::{Value, json};

/// How full its window is once it compacted it.
pub const COMPACTED: u64 = 300;

pub fn compacted(after: Option<u64>, asked: bool) -> Output {
    Output::Compacted { before: Some(1800), after, asked }
}

pub fn call(tool_id: String, name: &str, input: Value) -> Tool {
    Tool { tool_id, name: name.into(), input, ..Tool::default() }
}

/// A call that gives something to look at, and what it says of it.
pub fn shown(id: String, kind: &str) -> (Tool, &'static str) {
    let (name, input, document, output) = match kind {
        "diff" => {
            let old_text = "export function boot() {\n  return start();\n}".to_string();
            let new_text = "export function boot() {\n  return start({ warm: true });\n  log('booted');\n}".to_string();
            let path = "src/app.ts".to_string();
            let input = json!({ "file_path": path, "old_string": old_text, "new_string": new_text });
            ("Edit", input, Document::Diff { path, old_text, new_text }, "edited 1 file")
        }
        "image" => {
            let data =
                "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
            let (mime_type, alt) = ("image/png".into(), Some("one pixel".into()));
            let image = Document::Image { mime_type, data: data.into(), alt };
            ("Screenshot", json!({ "region": "window" }), image, "captured the window")
        }
        _ => {
            let title = Some("README.md".into());
            let text = "# README\n- the first item\n- the second item\n```ts\nexport const answer = 42;\n```".into();
            ("Read", json!({ "file_path": "README.md" }), Document::Markdown { title, text }, "read README.md")
        }
    };
    (Tool { documents: vec![document], ..call(id, name, input) }, output)
}

pub fn commands() -> Vec<Command> {
    let command = |name: &str, description: &str, hint: Option<&str>| Command {
        name: name.into(),
        description: Some(description.into()),
        hint: hint.map(Into::into),
    };
    vec![
        command("shout", "The prompt back in capitals", Some("<text>")),
        command("whisper", "The prompt back as it came", None),
    ]
}

pub fn tasks(list: &str) -> Vec<Task> {
    let status = |index| if index == 0 { TaskStatus::Completed } else { TaskStatus::Pending };
    let task = |(index, text): (usize, &str)| Task {
        id: format!("t{}", index + 1),
        text: text.trim().into(),
        status: status(index),
    };
    list.split(';').enumerate().map(task).collect()
}
