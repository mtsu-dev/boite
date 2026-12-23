//! The copy of a part that a page shows: enough to read the conversation, without what a card keeps folded.
//!
//! What a copy leaves out is named by a `*Deferred` field, and fetched when the card opens.

use api::messages::{Document, File, Image, Outline, Part, Thinking, Tool, ToolStatus};
use serde_json::{Value, json};

/// The light copy, or `None` when the part is light as it is.
pub fn copy(part: &Part) -> Option<Part> {
    match part {
        Part::Tool(tool) if tool.status != ToolStatus::Running => tool_copy(tool).map(Part::Tool),
        Part::Thinking(thinking) if thinking.text.len() > 400 => Some(Part::Thinking(Thinking {
            text: start(&thinking.text, 200).into(),
            title: thinking.title.clone().or_else(|| title(&thinking.text)),
            text_deferred: Some(true),
            ..thinking.clone()
        })),
        Part::Image(image) if image.data.len() > 8 << 10 => {
            let outline = outline(&image.data, &image.outline);
            Some(Part::Image(Image { data: String::new(), outline, ..image.clone() }))
        }
        Part::File(file) if file.data.len() > 8 << 10 => {
            let outline = outline(&file.data, &file.outline);
            Some(Part::File(File { data: String::new(), outline, ..file.clone() }))
        }
        _ => None,
    }
}

fn tool_copy(tool: &Tool) -> Option<Tool> {
    let mut copy = tool.clone();
    if let Some(output) = &mut copy.output {
        // A failure is read more often than a success: it keeps its first lines.
        let kept = match (tool.status, output.len()) {
            (ToolStatus::Done, 257..) => 0,
            (_, 16_385..) => 1024,
            _ => output.len(),
        };
        if kept < output.len() {
            *output = start(output, kept).into();
            copy.output_deferred = Some(true);
        }
    }
    if tool.input.to_string().len() > 16 << 10 {
        copy.input = preview(&tool.input, &mut 4096, 6);
        copy.input_deferred = Some(true);
    }
    if tool.documents.iter().map(size).sum::<usize>() > 64 << 10 {
        copy.documents.iter_mut().for_each(empty);
        copy.documents_deferred = Some(true);
    }
    let lighter = copy.output_deferred.is_some() || copy.input_deferred.is_some() || copy.documents_deferred.is_some();
    lighter.then_some(copy)
}

fn outline(data: &str, known: &Outline) -> Outline {
    // Base64: four letters for three bytes.
    Outline { data_deferred: Some(true), bytes: Some(data.len() as u64 * 3 / 4), ..known.clone() }
}

fn size(document: &Document) -> usize {
    match document {
        Document::Diff { old_text, new_text, .. } => old_text.len() + new_text.len(),
        Document::Markdown { text, .. } => text.len(),
        Document::Image { data, .. } => data.len(),
    }
}

/// Keeps what names the document.
fn empty(document: &mut Document) {
    match document {
        Document::Diff { old_text, new_text, .. } => (old_text.clear(), new_text.clear()).0,
        Document::Markdown { text, .. } => text.clear(),
        Document::Image { data, .. } => data.clear(),
    }
}

/// The start of a value: `room` letters of it, `depth` levels down.
fn preview(value: &Value, room: &mut usize, depth: usize) -> Value {
    let kept = match value {
        Value::String(text) => json!(start(text, (*room).min(1024))),
        Value::Array(items) if depth > 0 => {
            items.iter().map_while(|item| (*room > 0).then(|| preview(item, room, depth - 1))).collect()
        }
        Value::Object(fields) if depth > 0 => Value::Object(
            fields
                .iter()
                .map_while(|(name, value)| (*room > 0).then(|| (name.clone(), preview(value, room, depth - 1))))
                .collect(),
        ),
        Value::Array(_) => json!([]),
        Value::Object(_) => json!({}),
        plain => plain.clone(),
    };
    *room = room.saturating_sub(if kept.is_string() { kept.to_string().len() } else { 8 });
    kept
}

/// At most `limit` bytes of a text, cut between two words when it can be.
fn start(text: &str, limit: usize) -> &str {
    if text.len() <= limit {
        return text;
    }
    let cut = &text[..text.floor_char_boundary(limit)];
    cut.rfind(char::is_whitespace).map_or(cut, |space| &cut[..space])
}

/// What a reasoning is about: its last heading, or the first sentence of its last paragraph.
fn title(text: &str) -> Option<String> {
    let heading = |line: &str| line.trim().strip_prefix("**")?.strip_suffix("**").map(str::to_string);
    text.lines().rev().find_map(heading).or_else(|| {
        let last = text.trim_end().rsplit("\n\n").next()?.trim();
        let sentence = last.find(". ").map_or(last, |end| &last[..=end]);
        Some(start(sentence, 120).to_string()).filter(|title| !title.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_output_waits_for_its_card_to_open() {
        let tool = |output: &str, status| Part::Tool(Tool { output: Some(output.into()), status, ..Tool::default() });
        assert!(copy(&tool("short", ToolStatus::Done)).is_none());
        assert!(copy(&tool(&"x".repeat(300), ToolStatus::Running)).is_none());
        let Some(Part::Tool(light)) = copy(&tool(&"x".repeat(300), ToolStatus::Done)) else { panic!("a light copy") };
        assert_eq!((light.output.as_deref(), light.output_deferred), (Some(""), Some(true)));
    }

    #[test]
    fn a_large_input_keeps_its_first_fields() {
        let input = json!({ "path": "a.txt", "content": "word ".repeat(10_000), "after": 1 });
        let copy = tool_copy(&Tool { input, status: ToolStatus::Done, ..Tool::default() }).unwrap();
        assert_eq!(copy.input["path"], "a.txt");
        assert!(copy.input.to_string().len() < 5000);
    }

    #[test]
    fn a_reasoning_is_named_by_its_last_heading() {
        assert_eq!(title("**One**\n\ntext\n\n**Two**\n\nmore"), Some("Two".into()));
        assert_eq!(title("First. Second.\n\nThen this. And that."), Some("Then this.".into()));
    }
}
