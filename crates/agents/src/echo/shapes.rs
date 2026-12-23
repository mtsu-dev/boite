//! What the test agent shows: its calls, its steps and its own commands.

use api::{
    messages::{Document, Tool},
    threads::{Command, Task, TaskStatus},
};
use serde_json::{Value, json};

pub fn call(tool_id: String, name: &str, input: Value) -> Tool {
    Tool { tool_id, name: name.into(), input, ..Tool::default() }
}

/// A call that gives something to look at.
pub fn shown(id: String, kind: &str) -> Tool {
    let (name, input, document) = match kind {
        "diff" => {
            let old_text = "export function boot() {\n  return start();\n}".to_string();
            let new_text = "export function boot() {\n  return start({ warm: true });\n  log('booted');\n}".to_string();
            let path = "src/app.ts".to_string();
            let input = json!({ "file_path": path, "old_string": old_text, "new_string": new_text });
            ("Edit", input, Document::Diff { path, old_text, new_text })
        }
        "image" => {
            let data =
                "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
            let (mime_type, alt) = ("image/png".into(), Some("one pixel".into()));
            ("Screenshot", json!({ "region": "window" }), Document::Image { mime_type, data: data.into(), alt })
        }
        _ => {
            let title = Some("README.md".into());
            let text = "# README\n- the first item\n- the second item\n```ts\nexport const answer = 42;\n```".into();
            ("Read", json!({ "file_path": "README.md" }), Document::Markdown { title, text })
        }
    };
    Tool { documents: vec![document], ..call(id, name, input) }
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
