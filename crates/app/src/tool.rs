//! What an agent does between its words: a run of calls and thoughts is one line, which opens on each of them.

use crate::{
    app::Order,
    sheet::{Look, Setter, Sheet, meta},
    theme::{Face, RADIUS_SM, TEXT_BODY, TEXT_META, Theme, icon},
    words::Deed,
};
use api::messages::{Document, Part, Tool, ToolStatus};
use egui::{Align2, Color32, Rect, pos2, vec2};
use std::collections::HashSet;

const LINE: f32 = 30.0;
/// How much of an output is laid out until a person wants all of it.
const GLANCE: usize = 40;

/// The parts of one message that follow each other without a word to the person. `key` names the message.
pub fn run(set: &Setter, key: &str, parts: &[(usize, &Part)], opened: &HashSet<String>, width: f32) -> Sheet {
    let theme = set.theme;
    let calls = || parts.iter().filter_map(|(_, part)| if let Part::Tool(call) = part { Some(call) } else { None });
    let live = calls().find(|call| call.status == ToolStatus::Running);
    let name = live.map_or_else(|| summary(set, calls()), title);
    let ink = if live.is_some() { theme.accent } else { theme.muted };
    let key = format!("{key}/{}", parts.first().map_or(0, |(index, _)| *index));

    let mut sheet = Sheet::default();
    let mark = if calls().next().is_some() { icon::TERMINAL } else { icon::BRAIN };
    let open = head(set, &mut sheet, vec2(0.0, 0.0), width, Head { mark, name, ink, mono: false, key: &key }, opened);
    if open {
        let mut top = LINE + 4.0;
        for (index, part) in parts {
            let step = step(set, &format!("{key}/{index}"), part, opened, width - 23.0);
            sheet.place(&step, vec2(23.0, top));
            top += step.size.y + 4.0;
        }
        let rail = Rect::from_min_max(pos2(14.0, LINE + 4.0), pos2(15.0, top));
        sheet.fill(rail, 0, theme.border, Color32::TRANSPARENT);
    }
    sheet
}

struct Head<'a> {
    mark: char,
    name: String,
    ink: Color32,
    mono: bool,
    key: &'a str,
}

/// A line that opens and closes what is under it. Says whether it is open.
fn head(set: &Setter, sheet: &mut Sheet, at: egui::Vec2, width: f32, head: Head, opened: &HashSet<String>) -> bool {
    let theme = set.theme;
    let open = opened.contains(head.key);
    let rect = Rect::from_min_size(at.to_pos2(), vec2(width, LINE));
    let middle = rect.center().y;
    sheet.press(rect, head.name.clone(), Look::Bare, Order::Fold(head.key.into()));
    sheet.mark(Align2::CENTER_CENTER, pos2(at.x + 15.0, middle), set.icon(head.mark, 15.0, theme.subtle));
    let face = if head.mono { Face::Mono } else { Face::Text };
    let size = if head.key.matches('/').count() == 1 { TEXT_BODY } else { TEXT_META };
    let name = set.line(head.name, Theme::text(face, size, head.ink), width - 60.0);
    let right = at.x + 33.0 + name.size().x;
    sheet.mark(Align2::LEFT_CENTER, pos2(at.x + 33.0, middle), name);
    let chevron = if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT };
    sheet.mark(Align2::LEFT_CENTER, pos2(right + 8.0, middle), set.icon(chevron, 12.0, theme.subtle));
    open
}

fn step(set: &Setter, key: &str, part: &Part, opened: &HashSet<String>, width: f32) -> Sheet {
    let theme = set.theme;
    let mut sheet = Sheet::default();
    match part {
        Part::Thinking(thought) => {
            let first = thought.text.lines().find(|line| !line.trim().is_empty()).unwrap_or(set.words.thinking);
            let name = thought.title.clone().unwrap_or_else(|| first.trim_matches(['*', '#', ' ', '.']).into());
            let line = Head { mark: icon::BRAIN, name, ink: theme.muted, mono: false, key };
            if head(set, &mut sheet, vec2(0.0, 0.0), width, line, opened) {
                let format = Theme::text(Face::Text, TEXT_META, theme.muted);
                sheet.text(pos2(33.0, LINE + 8.0), set.text(thought.text.trim(), format, width - 40.0));
                sheet.size.y += 8.0;
            }
        }
        Part::Tool(call) => {
            let ink = if call.status == ToolStatus::Running { theme.accent } else { theme.muted };
            let line = Head { mark: mark(deed(&call.name)), name: title(call), ink, mono: true, key };
            let open = head(set, &mut sheet, vec2(0.0, 0.0), width, line, opened);
            let ending = match call.status {
                ToolStatus::Error => Some(set.words.failed),
                ToolStatus::Denied => Some(set.words.denied),
                ToolStatus::Running | ToolStatus::Done => None,
            };
            if let Some(ending) = ending {
                let word = meta(set, ending, theme.danger);
                sheet.mark(Align2::RIGHT_CENTER, pos2(width - 8.0, LINE / 2.0), word);
            }
            if open {
                body(set, &mut sheet, key, call, opened, width);
            }
        }
        _ => {}
    }
    sheet
}

fn body(set: &Setter, sheet: &mut Sheet, key: &str, call: &Tool, opened: &HashSet<String>, width: f32) {
    let input = serde_json::to_string_pretty(&call.input).unwrap_or_default();
    if call.documents.is_empty() {
        block(set, sheet, set.words.input, &input, width);
    }
    for document in &call.documents {
        match document {
            Document::Diff { path, old_text, new_text } => diff(set, sheet, path, old_text, new_text, width),
            Document::Markdown { title, text } => block(set, sheet, title.as_deref().unwrap_or_default(), text, width),
            // Not decoded yet: its words say what it is.
            Document::Image { alt, mime_type, .. } => {
                block(set, sheet, set.words.output, alt.as_ref().unwrap_or(mime_type), width);
            }
        }
    }
    let Some(output) = call.output.as_deref().filter(|output| !output.is_empty()) else { return };
    let all = format!("{key}/all");
    let glance = output.lines().nth(GLANCE).filter(|_| !opened.contains(&all));
    let Some(cut) = glance else { return block(set, sheet, set.words.output, output, width) };
    let cut = cut.as_ptr() as usize - output.as_ptr() as usize;
    block(set, sheet, set.words.output, &output[..cut], width);
    let name = meta(set, set.words.show_all, set.theme.muted);
    let rect = Rect::from_min_size(pos2(32.0, sheet.size.y), vec2(name.size().x + 16.0, 26.0));
    sheet.press(rect, set.words.show_all, Look::Bare, Order::Fold(all));
    sheet.mark(Align2::CENTER_CENTER, rect.center(), name);
}

/// A titled box of text as the agent or the tool wrote it.
fn block(set: &Setter, sheet: &mut Sheet, title: &str, text: &str, width: f32) {
    let theme = set.theme;
    let top = sheet.size.y + if sheet.size.y > LINE { 10.0 } else { 4.0 };
    let head = set.line(title, Theme::text(Face::Title, TEXT_META, theme.muted), width - 40.0);
    sheet.mark(Align2::LEFT_TOP, pos2(32.0, top), head);
    let format = Theme::text(Face::Mono, TEXT_META, theme.foreground);
    let said = set.text(text.trim_end_matches('\n'), format, width - 58.0);
    let ground = Rect::from_min_size(pos2(32.0, top + 24.0), vec2(width - 36.0, said.size().y + 18.0));
    sheet.fill(ground, RADIUS_SM, theme.surface_2, theme.border);
    sheet.text(ground.min + vec2(11.0, 9.0), said);
}

/// What changed in a file: the lines that went, then those that came, without what is the same around them.
fn diff(set: &Setter, sheet: &mut Sheet, path: &str, old: &str, new: &str, width: f32) {
    let theme = set.theme;
    let (old, new) = changed(old, new);
    let top = sheet.size.y + 4.0;
    let head = set.line(path, Theme::text(Face::Title, TEXT_META, theme.muted), width - 40.0);
    sheet.mark(Align2::LEFT_TOP, pos2(32.0, top), head);
    let mut top = top + 24.0;
    for (sign, lines, ink) in [("-", old, theme.danger), ("+", new, theme.success)] {
        if lines.is_empty() {
            continue;
        }
        let text: Vec<_> = lines.iter().take(GLANCE * 5).map(|line| format!("{sign} {line}")).collect();
        let said = set.text(text.join("\n"), Theme::text(Face::Mono, TEXT_META, theme.foreground), width - 58.0);
        let ground = Rect::from_min_size(pos2(32.0, top), vec2(width - 36.0, said.size().y + 8.0));
        sheet.fill(ground, RADIUS_SM, ink.gamma_multiply(0.12), Color32::TRANSPARENT);
        sheet.text(ground.min + vec2(11.0, 4.0), said);
        top = ground.bottom() + 2.0;
    }
}

/// The lines that differ, once those that start and end both texts are left out.
fn changed<'a>(old: &'a str, new: &'a str) -> (Vec<&'a str>, Vec<&'a str>) {
    let (mut old, mut new): (Vec<_>, Vec<_>) = (old.lines().collect(), new.lines().collect());
    let same = old.iter().zip(&new).take_while(|(old, new)| old == new).count();
    (old, new) = (old.split_off(same), new.split_off(same));
    while !old.is_empty() && old.last() == new.last() {
        old.pop();
        new.pop();
    }
    (old, new)
}

fn deed(name: &str) -> Deed {
    match name {
        "Shell" | "Bash" | "shell" | "exec_command" => Deed::Command,
        "Read" | "read" => Deed::Read,
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" | "apply_patch" | "edit" | "write" => Deed::Edit,
        "Grep" | "Glob" | "LS" | "grep" | "find" => Deed::Search,
        "WebFetch" | "WebSearch" => Deed::Web,
        "Agent" | "Task" => Deed::Agent,
        _ => Deed::Other,
    }
}

fn mark(deed: Deed) -> char {
    match deed {
        Deed::Command | Deed::Read | Deed::Edit | Deed::Search | Deed::Web | Deed::Other => icon::TERMINAL,
        Deed::Agent => icon::BRAIN,
    }
}

/// What a call is about: its command, its file, or its name.
pub fn title(call: &Tool) -> String {
    let about = ["command", "file_path", "path", "pattern", "query", "url", "description"];
    let said = about.iter().find_map(|key| call.input.get(key)?.as_str());
    match (deed(&call.name), said.and_then(|said| said.lines().next())) {
        (Deed::Command, Some(line)) => line.into(),
        (_, Some(line)) => format!("{} {line}", call.name),
        (_, None) => call.name.clone(),
    }
}

/// `Ran 2 commands, read 1 file`, in the order of what came first.
fn summary<'a>(set: &Setter, calls: impl Iterator<Item = &'a Tool>) -> String {
    let mut counts: Vec<(Deed, usize)> = Vec::new();
    for call in calls {
        let deed = deed(&call.name);
        match counts.iter_mut().find(|(known, _)| *known == deed) {
            Some((_, count)) => *count += 1,
            None => counts.push((deed, 1)),
        }
    }
    if counts.is_empty() {
        return set.words.thinking.into();
    }
    let said = counts.iter().enumerate().map(|(place, (deed, count))| {
        let words = set.words.deeds(*deed, *count);
        if place == 0 {
            words
        } else {
            words.chars().take(1).flat_map(char::to_lowercase).chain(words.chars().skip(1)).collect()
        }
    });
    said.collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_diff_leaves_out_what_is_the_same_around_it() {
        assert_eq!(changed("a\nb\nc\nd", "a\nB\nc\nd"), (vec!["b"], vec!["B"]));
        assert_eq!(changed("a\nb", "a\nx\nb"), (vec![], vec!["x"]));
        assert_eq!(changed("a\na", "a"), (vec!["a"], vec![]));
        assert_eq!(changed("same", "same"), (vec![], vec![]));
    }

    #[test]
    fn a_call_is_named_by_what_it_is_about() {
        let call = |name: &str, input| Tool { name: name.into(), input, ..Tool::default() };
        assert_eq!(title(&call("Shell", json!({ "command": "ls -l\npwd" }))), "ls -l");
        assert_eq!(title(&call("Read", json!({ "file_path": "a.rs" }))), "Read a.rs");
        assert_eq!(title(&call("Todo", json!(null))), "Todo");
    }
}
