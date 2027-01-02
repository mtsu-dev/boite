//! A step of an agent: what it is about in a line, and the card it opens on, with all that came of it.

mod says;

pub use says::{is_for, says, searches_web};

use crate::{
    app::Order,
    decision::Verdict,
    diff,
    pictures::Picture,
    runs::Fold,
    sheet::{Look, Setter, Sheet, meta},
    texts::{DENIED, GONE_DETAILS, GONE_PICTURE, SHOW_ALL, Text},
    theme::{Face, RADIUS_SM, TEXT_BODY, Theme},
    words::Words,
    work::Source,
};
use api::{
    messages::{Document, Gone, Part, Tool, ToolStatus},
    questions::QuestionAnswer,
    steps::Deed,
};
use egui::{Align2, Rect, pos2, vec2};

const ALLOWED: Text = Text("Allowed by you", "Autorisé par vous");

/// How many lines of an output or of a change are laid out until a person wants all of it.
const GLANCE: usize = 12;

/// What is said of a step.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct About {
    pub deed: Option<Deed>,
    /// A command, a file, the words of a thought.
    pub name: String,
    /// Whether the name is that of a thing, and not words.
    pub code: bool,
    /// What came of it, shortly.
    pub detail: String,
    /// The lines an edit added and took away.
    pub changed: (usize, usize),
}

/// What the part a step comes from says of it.
pub fn about(words: &Words, parts: &[Part], index: usize) -> About {
    match parts.get(index) {
        Some(Part::Thinking(thought)) => {
            let first = thought.text.lines().find(|line| !line.trim().is_empty()).unwrap_or_default();
            let name = thought.title.clone().unwrap_or_else(|| first.trim_matches(['*', '#', ' ']).into());
            About { name, ..About::default() }
        }
        Some(Part::Tool(call)) => About {
            deed: call.deed,
            name: subject(call).unwrap_or(&call.name).into(),
            code: true,
            detail: outcome(words, call),
            changed: match (call.deed, diff::count(&change(&parts[index]))) {
                // A light copy only knows how many there are.
                (Some(Deed::Edit), (0, 0)) => (call.lines.unwrap_or_default() as usize, 0),
                (_, changed) => changed,
            },
        },
        Some(asked @ Part::Permission { tool_name, .. }) => {
            // It is asked for the call before it.
            let call = parts[..index]
                .iter()
                .rev()
                .find_map(|part| if let Part::Tool(call) = part { Some(call) } else { None });
            let detail = match Verdict::of(asked) {
                Some(Verdict::Allowed) => words.say(ALLOWED),
                Some(verdict) => words.say(verdict.receipt()).trim_end_matches([' ', '\u{a0}', ':', '{', '}']),
                None => "",
            };
            let name = call.and_then(subject).unwrap_or(tool_name).into();
            About { name, code: true, detail: detail.into(), ..About::default() }
        }
        Some(Part::Question { text, options, answer, .. }) => {
            let said = |answer: &QuestionAnswer| {
                let picked = options.iter().filter(|option| answer.option_ids.contains(&option.id));
                picked.map(|option| option.label.clone()).chain(answer.text.clone()).collect::<Vec<_>>().join(", ")
            };
            let detail = answer.as_ref().and_then(|answer| answer.as_ref()).map(said).unwrap_or_default();
            About { name: text.clone(), detail, ..About::default() }
        }
        _ => About::default(),
    }
}

/// What it is for. A shell is its command, whatever that one does. Until its agent has written what it asks, its name
/// is all there is to tell.
pub fn deed(call: &Tool) -> Deed {
    let known = command(call).map(|_| Deed::Command).or(call.deed);
    known.or_else(|| Deed::named(&call.name)).unwrap_or(Deed::Other)
}

pub fn command(call: &Tool) -> Option<&str> {
    ["command", "cmd"].iter().find_map(|key| call.input.get(key)?.as_str())
}

pub fn runs(call: &Tool) -> bool {
    call.status == ToolStatus::Running
}

/// What a call is about: its command, its file.
pub fn subject(call: &Tool) -> Option<&str> {
    let about = ["command", "cmd", "file_path", "path", "pattern", "query", "url", "description"];
    about.iter().find_map(|key| call.input.get(key)?.as_str())?.lines().next()
}

/// What a call is about, with the name of its tool unless it is a command.
pub fn title(call: &Tool) -> String {
    match (deed(call), subject(call)) {
        (Deed::Command, Some(line)) => line.into(),
        (_, Some(line)) => format!("{} {line}", call.name),
        // A tool nobody knows is told by the first words it was given.
        (_, None) => {
            let given = call.input.as_object().and_then(|all| all.values().find_map(|one| one.as_str()));
            let line = given.and_then(|text| text.lines().next()).filter(|line| !line.is_empty());
            line.map_or_else(|| call.name.clone(), |line| format!("{} {line}", call.name))
        }
    }
}

fn outcome(words: &Words, call: &Tool) -> String {
    let last = || call.output.as_deref().and_then(|output| output.lines().rev().find(|line| !line.trim().is_empty()));
    match (call.status, call.deed, &call.summary) {
        (ToolStatus::Denied, ..) => words.say(DENIED).into(),
        (_, Some(Deed::Edit), _) => String::new(),
        (_, _, Some(summary)) => summary.clone(),
        (ToolStatus::Done, Some(Deed::Read | Deed::Search | Deed::Web), None) => {
            call.lines.filter(|lines| *lines > 0).map(|lines| words.lines(lines)).unwrap_or_default()
        }
        _ => last().unwrap_or_default().trim().into(),
    }
}

/// The lines an edit took away and brought, in all of its files.
pub fn change(part: &Part) -> Vec<(diff::Side, &str)> {
    let Part::Tool(Tool { documents, .. }) = part else {
        return Vec::new();
    };
    let texts = documents.iter().filter_map(|document| match document {
        Document::Diff { old_text, new_text, .. } => Some((old_text, new_text)),
        Document::Markdown { .. } | Document::Image { .. } => None,
    });
    texts.flat_map(|(old, new)| diff::lines(old, new)).collect()
}

/// Whether the page only has a light copy of a call.
pub fn is_light(part: &Part) -> bool {
    matches!(part, Part::Tool(call)
        if [call.input_deferred, call.output_deferred, call.documents_deferred].contains(&Some(true)))
}

/// Whether a call changed a file, or does.
pub fn edits(call: &Tool) -> bool {
    deed(call) == Deed::Edit && !matches!(call.status, ToolStatus::Error | ToolStatus::Denied)
}

/// Whether what a call made is the point: a page or a picture has a line of its own, and so has a change unless they are
/// `grouped`. Whoever reads a file made nothing.
pub fn stands_alone(call: &Tool, grouped: bool) -> bool {
    let made = call.documents.iter().any(|made| !grouped || !matches!(made, Document::Diff { .. }));
    if made { deed(call) != Deed::Read } else { !grouped && edits(call) }
}

/// Whether a step has more than its line to show.
pub fn opens(part: &Part) -> bool {
    match part {
        Part::Thinking(thought) => {
            thought.text_deferred == Some(true)
                || thought.text.trim().contains('\n')
                || thought.title.is_some() && !thought.text.is_empty()
                || thought.text.len() > 90
        }
        Part::Tool(call) => {
            is_light(part)
                || !call.documents.is_empty()
                || call.output.as_deref().is_some_and(|output| !output.trim().is_empty())
                || subject(call).is_some()
                || call.gone.is_some()
        }
        _ => false,
    }
}

/// What a card shows, `None` for a step that has nothing more than its line.
pub fn card(set: &Setter, from: Source, part: &Part, all: bool, width: f32) -> Option<Sheet> {
    let most = if all { usize::MAX } else { GLANCE };
    let mut card = Card { set, sheet: Sheet::default(), width, most, from };
    match part {
        Part::Thinking(thought) if opens(part) => {
            let format = Theme::text(Face::Text, TEXT_BODY, set.theme.muted);
            card.sheet.text(pos2(0.0, 2.0), set.text(thought.text.trim(), format, width - 12.0));
        }
        Part::Tool(call) => card.call(call),
        _ => return None,
    }
    (card.sheet.size.y > 0.0).then_some(card.sheet)
}

struct Card<'a> {
    set: &'a Setter<'a>,
    sheet: Sheet,
    width: f32,
    most: usize,
    from: Source,
}

impl Card<'_> {
    fn call(&mut self, call: &Tool) {
        let is_bare = call.gone == Some(Gone::Details);
        for (index, document) in call.documents.iter().enumerate() {
            match document {
                Document::Image { .. } if is_bare => {}
                Document::Image { .. } if call.gone.is_some() => self.told(GONE_PICTURE),
                Document::Diff { path: name, .. } | Document::Markdown { title: Some(name), .. } if is_bare => {
                    self.head(name);
                }
                Document::Diff { path, old_text, new_text } => {
                    self.head(path);
                    self.change(path, old_text, new_text);
                }
                Document::Markdown { title, text } => {
                    self.head(title.as_deref().unwrap_or_default());
                    self.text(text);
                }
                Document::Image { alt, mime_type, .. } => self.picture(index, alt.as_ref().unwrap_or(mime_type)),
            }
        }
        let output = call.output.as_deref().unwrap_or_default().trim_end();
        match command(call) {
            Some(command) => self.text(format!("$ {command}\n{output}").trim_end()),
            None => {
                // What its line does not say already.
                let fields = call.input.as_object().map_or(0, |input| input.len());
                match subject(call) {
                    _ if !call.documents.is_empty() => {}
                    Some(subject) if fields == 1 => self.head(subject),
                    _ if fields > 0 => self.text(&serde_json::to_string_pretty(&call.input).unwrap_or_default()),
                    _ => {}
                }
                self.text(output);
            }
        }
        if is_bare {
            self.told(GONE_DETAILS);
        }
    }

    /// A line of Boite about the step.
    fn told(&mut self, says: Text) {
        let line = meta(self.set, self.set.words.say(says), self.set.theme.muted);
        let place = Rect::from_min_size(pos2(0.0, self.top()), line.size());
        self.sheet.told(place, line.text(), false);
        self.sheet.mark(Align2::LEFT_TOP, place.min, line);
    }

    fn head(&mut self, name: &str) {
        if !name.is_empty() {
            let top = self.top();
            let name = self.set.line(name, Theme::text(Face::Mono, diff::CODE, self.set.theme.suggestion), self.width);
            self.sheet.mark(Align2::LEFT_TOP, pos2(0.0, top), name);
        }
    }

    fn top(&self) -> f32 {
        if self.sheet.size.y > 0.0 { self.sheet.size.y + 6.0 } else { 0.0 }
    }

    fn change(&mut self, path: &str, old: &str, new: &str) {
        let lines = diff::lines(old, new);
        let top = self.top();
        let shown = diff::sheet(self.set, path, &lines[..lines.len().min(self.most)], self.width, 7);
        self.sheet.place(&shown, vec2(0.0, top));
        if lines.len() > self.most {
            self.more();
        }
    }

    fn picture(&mut self, document: usize, name: &str) {
        let place = Rect::from_min_size(pos2(0.0, self.top()), vec2(self.width.min(560.0), 320.0));
        let (message, part) = self.from;
        let picture = Picture { message, part, document: Some(document), side: 0 };
        let picture = picture.at(place.width(), self.set.ctx.pixels_per_point());
        self.sheet.picture(place, picture, 7, false);
        self.sheet.press(place, name, Look::Drawn, Order::Look(picture, name.into()));
    }

    /// Text as the agent or its tool wrote it.
    fn text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let cut = text.lines().nth(self.most).map(|cut| cut.as_ptr() as usize - text.as_ptr() as usize);
        let mut format = Theme::text(Face::Mono, diff::CODE, self.set.theme.foreground);
        format.line_height = Some(diff::LEADING);
        let said = self.set.text(text[..cut.unwrap_or(text.len())].trim_end(), format, self.width - 22.0);
        let ground = Rect::from_min_size(pos2(0.0, self.top()), vec2(self.width, said.size().y + 12.0));
        self.sheet.fill(ground, RADIUS_SM, self.set.theme.surface_2, self.set.theme.border);
        self.sheet.text(ground.min + vec2(11.0, 6.0), said);
        if cut.is_some() {
            self.more();
        }
    }

    fn more(&mut self) {
        let words = self.set.words;
        let name = meta(self.set, words.say(SHOW_ALL), self.set.theme.muted);
        let rect = Rect::from_min_size(pos2(0.0, self.sheet.size.y + 2.0), vec2(name.size().x + 16.0, 26.0));
        self.sheet.press(rect, words.say(SHOW_ALL), Look::Bare, Order::Fold(Fold::Output(self.from)));
        self.sheet.mark(Align2::CENTER_CENTER, rect.center(), name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{RequestId, messages::Decision};
    use serde_json::json;

    fn call(name: &str, deed: Deed, input: serde_json::Value) -> Tool {
        Tool { name: name.into(), deed: Some(deed), input, status: ToolStatus::Done, ..Tool::default() }
    }

    #[test]
    fn a_call_is_named_by_what_it_is_about() {
        assert_eq!(title(&call("Shell", Deed::Command, json!({ "command": "ls -l\npwd" }))), "ls -l");
        assert_eq!(title(&call("Read", Deed::Read, json!({ "file_path": "a.rs" }))), "Read a.rs");
        assert_eq!(title(&call("Todo", Deed::Other, json!(null))), "Todo");
    }

    #[test]
    fn a_step_says_what_came_of_it() {
        let words = Words::of("fr");
        let said = |call: Tool| about(words, &[Part::Tool(call)], 0);
        let ran = Tool {
            output: Some("one\n41 tests\n\n".into()),
            ..call("Bash", Deed::Command, json!({ "command": "test" }))
        };
        assert_eq!((said(ran.clone()).name, said(ran).detail), ("test".into(), "41 tests".into()));
        let read = Tool { lines: Some(118), ..call("Read", Deed::Read, json!({ "file_path": "a.rs" })) };
        assert_eq!(said(read).detail, "118 lignes");
        let change = Document::Diff { path: "a".into(), old_text: "a\nb".into(), new_text: "a\nc\nd".into() };
        let edit = Tool { documents: vec![change], ..call("Edit", Deed::Edit, json!({ "file_path": "a" })) };
        assert_eq!(said(edit).changed, (2, 1));
        let light = Tool { lines: Some(38), ..call("Edit", Deed::Edit, json!({ "file_path": "a" })) };
        assert_eq!(said(light).changed, (38, 0));
    }

    #[test]
    fn a_step_whose_details_are_gone_opens_to_say_so() {
        let bare = call("Todo", Deed::Other, json!({}));
        assert!(!opens(&Part::Tool(bare.clone())));
        assert!(opens(&Part::Tool(Tool { gone: Some(Gone::Details), ..bare })));
    }

    #[test]
    fn a_permission_is_named_by_the_call_it_is_for() {
        let run = Part::Tool(call("Bash", Deed::Command, json!({ "command": "rm -rf target" })));
        let (request_id, decision) = (RequestId::new(), Some(Decision::Allow));
        let (unanswered, started_at, finished_at) = (None, None, None);
        for (by_script, who) in [(None, "Autorisé par vous"), (Some(true), "Autorisé par un script")] {
            let tool_name = "Bash".into();
            let asked =
                Part::Permission { request_id, tool_name, decision, unanswered, by_script, started_at, finished_at };
            let said = about(Words::of("fr"), &[run.clone(), asked], 1);
            assert_eq!((&*said.name, &*said.detail), ("rm -rf target", who));
        }
    }
}
