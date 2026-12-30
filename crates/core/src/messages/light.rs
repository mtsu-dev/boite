//! The copy of a part that a page shows: enough to read the conversation, without what a card keeps folded.
//!
//! What a copy leaves out is named by a `*Deferred` field, and fetched when the card opens. The journal keeps the
//! lightest copy beside the whole: a client that asks for less than that is given one made for it.

use crate::{attachments, order};
use api::messages::{
    Document, File, Head, Image, Light, MessageState, Omit, Outline, Part, Role, Thinking, Tool, ToolStatus,
};
use serde::Deserialize;
use serde_json::{Value, json};

/// The longest text of a picture that a page has inside itself.
const INSIDE: usize = 8 << 10;
/// The longer side of such a picture. A small file can be a huge drawing.
const SMALL: u32 = 192;

/// Who reads a part, and what of.
#[derive(Clone, Copy)]
pub struct Look {
    light: Light,
    role: Role,
    /// Its message is still being written.
    is_open: bool,
    /// It is told as it happens, to somebody who may have its card open.
    is_live: bool,
    /// Its message is too heavy: whatever can be fetched is left out.
    is_strict: bool,
}

impl Look {
    /// What the journal keeps beside the whole.
    pub fn kept(role: Role) -> Self {
        Self { light: Light::PAGE, role, is_open: false, is_live: false, is_strict: false }
    }

    pub fn page(light: Light, head: &Head) -> Self {
        Self { light, is_open: head.state == MessageState::Streaming, ..Self::kept(head.role) }
    }

    pub fn live(light: Light) -> Self {
        Self { light, is_live: true, ..Self::kept(Role::Assistant) }
    }

    /// The same for a message that is too heavy.
    pub fn strict(self) -> Self {
        Self { is_strict: true, ..self }
    }

    /// Whether it wants none of the words of this copy.
    pub fn takes_out(&self, copy: &str) -> bool {
        self.light.omit_thinking && copy.starts_with(r#"{"type":"thinking"#)
    }

    fn outputs(&self) -> bool {
        self.light.compact_tools || self.light.compact_tool_parts
    }

    /// Calls that are taken out give the other parts other places, which is where reasoning is fetched by.
    fn thoughts(&self) -> bool {
        self.light.compact_thinking && self.light.omit_tools.is_none() && !self.is_open && !self.is_live
    }

    /// Whether this reader wants the bytes of a file later.
    fn defers(&self, is_image: bool, mime_type: &str) -> bool {
        // A page checks what an agent made before it shows it.
        let checked = mime_type == "application/pdf" || mime_type.starts_with("image/") && !is_picture(mime_type);
        if is_image {
            self.light.compact_images
        } else {
            self.light.compact_files && (self.role == Role::User || !checked)
        }
    }
}

/// What a copy says of itself.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Marks {
    r#type: String,
    mime_type: String,
    text_deferred: bool,
    output_deferred: bool,
    input_deferred: bool,
    documents_deferred: bool,
    pub data_deferred: bool,
}

impl Marks {
    /// Whether the copy leaves out nothing that this reader wants.
    pub fn suit(&self, look: Look) -> bool {
        !look.is_strict
            && (!self.text_deferred || look.thoughts())
            && (!self.output_deferred || look.outputs())
            && (!(self.input_deferred || self.documents_deferred) || look.light.compact_tool_parts)
            && (!self.data_deferred || look.defers(self.r#type == "image", &self.mime_type))
    }
}

/// Whether a reader gets this part at all.
pub fn is_left_out(part: &str, omit: Option<Omit>) -> bool {
    let is_call = || part.starts_with(r#"{"type":"tool","#);
    match omit {
        None => false,
        Some(Omit::All) => is_call(),
        Some(Omit::Running) => {
            is_call()
                && matches!(serde_json::from_str(part), Ok(Part::Tool(tool)) if tool.status == ToolStatus::Running)
        }
    }
}

/// The copy for this reader, or `None` when it gets the part as it is.
pub fn copy(part: &Part, look: Look) -> Option<Part> {
    match part {
        Part::Tool(tool) if tool.status != ToolStatus::Running => tool_copy(tool, look).map(Part::Tool),
        Part::Thinking(thinking) if look.light.omit_thinking && !look.is_live => {
            let omitted = thinking.omitted.unwrap_or(0) + thinking.text.encode_utf16().count() as u64;
            let left = Thinking { text: String::new(), omitted: Some(omitted), ..thinking.clone() };
            (!thinking.text.is_empty()).then_some(Part::Thinking(left))
        }
        Part::Thinking(thinking) if look.thoughts() => thought(thinking).map(Part::Thinking),
        Part::Image(image) if look.defers(true, &image.mime_type) => {
            let outline = outline(&image.data, &image.outline, true, look)?;
            Some(Part::Image(Image { data: String::new(), outline, ..image.clone() }))
        }
        Part::File(file) if look.defers(false, &file.mime_type) => {
            let outline = outline(&file.data, &file.outline, is_picture(&file.mime_type), look)?;
            Some(Part::File(File { data: String::new(), outline, ..file.clone() }))
        }
        _ => None,
    }
}

/// The start of a long reasoning, unless it saves too little to be fetched later.
fn thought(thinking: &Thinking) -> Option<Thinking> {
    let text = start(&thinking.text, 200);
    let title = thinking.title.clone().or_else(|| title(&thinking.text));
    let kept = text.len() + title.as_ref().map_or(0, String::len) + 34;
    (thinking.text.len() > 400 && !text.trim().is_empty() && kept + 200 <= thinking.text.len()).then(|| Thinking {
        text: text.into(),
        title,
        text_deferred: Some(true),
        ..thinking.clone()
    })
}

fn tool_copy(tool: &Tool, look: Look) -> Option<Tool> {
    let mut copy = tool.clone();
    if let Some(output) = copy.output.as_mut().filter(|_| look.outputs()) {
        // A failure is read more often than a success: it keeps its first lines.
        let long = if look.is_strict { 1024 } else { 16 << 10 };
        let kept = match output.len() {
            257.. if tool.status == ToolStatus::Done && !look.is_live => 0,
            length if length > long => 1024,
            length => length,
        };
        if kept < output.len() {
            *output = cut(output, kept).into();
            copy.output_deferred = Some(true);
        }
    }
    if look.light.compact_tool_parts {
        let (input, documents) = if look.is_strict { (4 << 10, 0) } else { (16 << 10, 64 << 10) };
        if tool.input.to_string().len() > input {
            copy.input = preview(&tool.input, &mut 4096, 6);
            copy.input_deferred = Some(true);
        }
        if tool.documents.iter().map(size).sum::<usize>() > documents {
            copy.documents.iter_mut().for_each(empty);
            copy.documents_deferred = Some(true);
        }
    }
    (copy != *tool).then_some(copy)
}

/// What stands for the bytes of a file, or `None` when they stay: those of a small picture that nobody sent.
fn outline(data: &str, known: &Outline, is_picture: bool, look: Look) -> Option<Outline> {
    if data.is_empty() || data.starts_with("upload:") {
        return None;
    }
    let size = is_picture.then(|| attachments::measure(data)).flatten();
    let is_small = size.is_some_and(|(width, height)| data.len() <= INSIDE && width.max(height) <= SMALL);
    if is_small && !look.is_strict && look.role != Role::User {
        return None;
    }
    let (width, height) = size.unzip();
    let bytes =
        Some(data.len() as u64 / 4 * 3 - data.bytes().rev().take_while(|letter| *letter == b'=').count() as u64);
    Some(Outline {
        data_deferred: Some(true),
        bytes,
        width: known.width.or(width),
        height: known.height.or(height),
        ..known.clone()
    })
}

/// Whether every client draws it.
fn is_picture(mime_type: &str) -> bool {
    matches!(mime_type, "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/bmp" | "image/avif")
}

/// The longest texts of a message that is too heavy even so, cut until it fits. They say how much went.
pub fn cut_texts(parts: &mut [Part], mut excess: usize) {
    let mut texts: Vec<_> = parts
        .iter_mut()
        .filter_map(|part| match part {
            Part::Text(text) => {
                text.more.remove("displayText");
                Some((&mut text.text, &mut text.omitted))
            }
            Part::Thinking(thinking) => Some((&mut thinking.text, &mut thinking.omitted)),
            _ => None,
        })
        .collect();
    order::by_key(&mut texts, |(text, _)| std::cmp::Reverse(text.len()));
    for (text, omitted) in texts {
        let kept = text.floor_char_boundary(text.len().saturating_sub(excess));
        excess -= text.len() - kept;
        *omitted = Some(omitted.unwrap_or(0) + text[kept..].encode_utf16().count() as u64).filter(|gone| *gone > 0);
        text.truncate(kept);
    }
}

fn size(document: &Document) -> usize {
    match document {
        Document::Diff { old_text, new_text, .. } => old_text.len() + new_text.len(),
        Document::Markdown { text, .. } => text.len(),
        Document::Image { data, .. } => data.len(),
    }
}

/// Keeps what names the document.
pub fn empty(document: &mut Document) {
    match document {
        Document::Diff { old_text, new_text, .. } => (old_text.clear(), new_text.clear()).0,
        Document::Markdown { text, .. } => text.clear(),
        Document::Image { data, .. } => data.clear(),
    }
}

/// The start of a value: `room` letters of it, `depth` levels down.
fn preview(value: &Value, room: &mut usize, depth: usize) -> Value {
    let kept = match value {
        Value::String(text) => json!(cut(text, (*room).min(1024))),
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

/// At most `limit` bytes of a text.
fn cut(text: &str, limit: usize) -> &str {
    &text[..text.floor_char_boundary(limit)]
}

/// The same, between two words when there is a space near the end.
fn start(text: &str, limit: usize) -> &str {
    let cut = cut(text, limit);
    cut.rfind(' ').filter(|space| text.len() > limit && space * 5 >= limit * 4).map_or(cut, |space| &cut[..space])
}

/// What a reasoning is about: its last heading, or the first sentence of its last paragraph.
pub fn title(text: &str) -> Option<String> {
    let heading = |line: &str| line.trim().strip_prefix("**")?.strip_suffix("**").map(|words| words.trim().to_string());
    let found = text.lines().rev().find_map(heading).filter(|words| !words.is_empty() && !words.contains('*'));
    let found = found.or_else(|| {
        let lines: Vec<_> = text.trim_end().lines().collect();
        let first = lines.iter().rposition(|line| line.trim().is_empty()).map_or(0, |blank| blank + 1);
        let line = lines.get(first)?.replace("**", "").replace("__", "").replace('`', "");
        let line = line.trim_start_matches(|c: char| "#>*-".contains(c) || c.is_whitespace()).trim_end();
        let ends = |(at, mark): &(usize, char)| {
            matches!(mark, '.' | '!' | '?') && line[at + 1..].chars().next().is_none_or(char::is_whitespace)
        };
        let end = line.char_indices().find(ends).map_or(line.len(), |(at, mark)| at + usize::from(mark != '.'));
        Some(line[..end].trim().to_string()).filter(|sentence| !sentence.is_empty())
    });
    found.map(|title| cut(&title, 200).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(part: &Part) -> Option<Part> {
        copy(part, Look::kept(Role::Assistant))
    }

    #[test]
    fn a_long_output_waits_for_its_card_to_open() {
        let tool =
            |output: usize, status| Part::Tool(Tool { output: Some("x".repeat(output)), status, ..Tool::default() });
        assert!(kept(&tool(256, ToolStatus::Done)).is_none());
        assert!(kept(&tool(300, ToolStatus::Running)).is_none());
        let shown = |part: &Part, look| match copy(part, look) {
            Some(Part::Tool(light)) => (light.output.unwrap().len(), light.output_deferred),
            _ => panic!("a light copy"),
        };
        assert_eq!(shown(&tool(300, ToolStatus::Done), Look::kept(Role::Assistant)), (0, Some(true)));
        // A card that is open keeps what it showed, and so does one that failed.
        let live = Look::live(Light { compact_tools: true, ..Light::default() });
        assert!(copy(&tool(16 << 10, ToolStatus::Done), live).is_none());
        assert_eq!(shown(&tool(17 << 10, ToolStatus::Done), live), (1024, Some(true)));
        assert_eq!(shown(&tool(17 << 10, ToolStatus::Error), Look::kept(Role::Assistant)), (1024, Some(true)));
        assert!(copy(&tool(17 << 10, ToolStatus::Done), Look::live(Light::default())).is_none());
    }

    #[test]
    fn a_large_input_keeps_its_first_fields() {
        let input = json!({ "path": "a.txt", "content": "word ".repeat(10_000), "after": 1 });
        let Some(Part::Tool(copy)) = kept(&Part::Tool(Tool { input, status: ToolStatus::Done, ..Tool::default() }))
        else {
            panic!("a light copy")
        };
        assert_eq!(copy.input["path"], "a.txt");
        assert!(copy.input.to_string().len() < 5000);
    }

    #[test]
    fn a_reasoning_is_named_by_its_last_heading() {
        assert_eq!(title("**One**\n\ntext\n\n**Two**\n\nmore"), Some("Two".into()));
        assert_eq!(title("First. Second.\n\n- Then `this`. And that."), Some("Then this".into()));
        assert_eq!(title("Is it 3.5? Yes."), Some("Is it 3.5?".into()));
        assert_eq!(title(" \n"), None);
    }

    #[test]
    fn a_text_that_is_too_heavy_says_how_much_of_it_is_gone() {
        let mut parts = [Part::from("a".repeat(50)), Part::from("\u{e9}".repeat(50))];
        cut_texts(&mut parts, 60);
        let left = parts.map(|part| match part {
            Part::Text(text) => (text.text.chars().count(), text.omitted),
            _ => panic!("a text"),
        });
        assert_eq!(left, [(50, None), (20, Some(30))]);
    }
}
