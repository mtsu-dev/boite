//! What a turn changed: how many lines at the end of its last run, and the files under it once a person asks.

use crate::{
    app::Order,
    diff,
    panel::{Surface, Wish},
    runs::{CARD, Fold, GAP, Line, MIDDLE, card, under},
    said::Scene,
    sheet::{Look, Sheet, meta},
    store::Conversation,
    texts::{FILE, FILES, Text},
    theme::{Face, TEXT_META, Theme, icon},
    tool,
    work::Source,
};
use api::{
    TurnId,
    messages::{Part, ToolStatus},
    steps::Deed,
};
use egui::{Align2, Galley, Rect, pos2, text::LayoutJob, vec2};
use std::{rc::Rc, sync::Arc};

const SHOW_DIFF: Text = Text("Show diff", "Voir le diff");
const HIDE_DIFF: Text = Text("Hide diff", "Masquer le diff");
const ALL_CHANGES: Text = Text("All changes in this folder", "Tous les changements du dossier");
pub const CHANGED_FILES: Text = Text("Changed files", "Fichiers modifiés");

/// A file a turn changed: how many lines came and went, and the calls that did it.
pub struct Edit {
    path: String,
    changed: (usize, usize),
    from: Vec<Source>,
}

/// What a turn changed, and where it did last.
#[derive(Default)]
pub struct Edits {
    pub files: Vec<Edit>,
    pub last: Option<Source>,
}

pub fn of(scene: &Scene, turn: TurnId) -> Rc<Edits> {
    scene.shapes.edits(turn, || read(scene, turn))
}

fn read(scene: &Scene, turn: TurnId) -> Edits {
    let mut edits: Vec<Edit> = Vec::new();
    let mut last = None;
    for message in scene.open.messages.iter().filter(|message| message.head.turn_id == turn) {
        for (index, part) in message.parts.iter().enumerate() {
            let Part::Tool(call) = part else { continue };
            let about = (tool::deed(call) == Deed::Edit && call.status == ToolStatus::Done)
                .then(|| tool::about(scene.set.words, &message.parts, index));
            let Some(((come, gone), path)) = about.map(|about| about.changed).zip(tool::subject(call)) else {
                continue;
            };
            last = Some((message.head.id, index));
            let at = edits.iter().position(|edit| edit.path == path).unwrap_or_else(|| {
                edits.push(Edit { path: path.into(), changed: (0, 0), from: Vec::new() });
                edits.len() - 1
            });
            edits[at].changed = (edits[at].changed.0 + come, edits[at].changed.1 + gone);
            edits[at].from.push((message.head.id, index));
        }
    }
    Edits { files: edits, last }
}

/// The calls that changed what a fold is about: a page may only know light copies of them.
pub fn changers(open: &Conversation, fold: Fold) -> Vec<Source> {
    let turn = match fold {
        Fold::Step(step) | Fold::Output(step) => return vec![step],
        Fold::Diff(turn) => turn,
        Fold::File((message, _)) => match open.messages.iter().find(|known| known.head.id == message) {
            Some(message) => message.head.turn_id,
            None => return Vec::new(),
        },
        _ => return Vec::new(),
    };
    let messages = open.messages.iter().filter(|message| message.head.turn_id == turn);
    let parts =
        messages.flat_map(|message| (0..).zip(&message.parts).map(|(index, part)| ((message.head.id, index), part)));
    let edits = parts.filter(|(_, part)| matches!(part, Part::Tool(call) if tool::deed(call) == Deed::Edit));
    edits.map(|(from, _)| from).collect()
}

/// At the right end of a line, how much the turn changed, and under it the files a person wants to see.
pub fn show(scene: &Scene, sheet: &mut Sheet, turn: TurnId, edits: &[Edit], width: f32) {
    let left = whole(scene, sheet, turn, edits, (width, MIDDLE));
    let said = tally(scene, edits, !are_told(edits));
    let from = left - 9.0 - said.size().x;
    count(scene, sheet, turn, said, (from, MIDDLE));
    sheet.place(&files(scene, turn, edits, width), vec2(0.0, sheet.size.y));
}

/// From there on a line, how many files the turn changed and by how much. Says where that ends.
pub fn counted(scene: &Scene, sheet: &mut Sheet, turn: TurnId, edits: &[Edit], at: (f32, f32)) -> f32 {
    count(scene, sheet, turn, tally(scene, edits, true), at)
}

/// Whether the calls said which lines they changed.
fn are_told(edits: &[Edit]) -> bool {
    edits.iter().any(|edit| edit.changed != (0, 0))
}

/// How many lines came and went, after the count of the files when it is `named`.
fn tally(scene: &Scene, edits: &[Edit], named: bool) -> Arc<Galley> {
    let set = scene.set;
    let all = edits.iter().fold((0, 0), |all, edit| (all.0 + edit.changed.0, all.1 + edit.changed.1));
    let lines = diff::tally(set, all);
    if !named {
        return lines;
    }
    let files = if edits.len() == 1 { set.words.say(FILE).into() } else { set.words.fill(FILES, edits.len()) };
    let mut said = LayoutJob::default();
    let comma = if lines.job.sections.is_empty() { "" } else { "," };
    said.append(&format!("{files}{comma}"), 0.0, Theme::text(Face::Text, TEXT_META, set.theme.muted));
    for section in &lines.job.sections {
        let part = section.byte_range.start.0..section.byte_range.end.0;
        said.append(&lines.job.text[part], 4.0, section.format.clone());
    }
    set.job(said)
}

/// Such a count, which opens on the files.
fn count(scene: &Scene, sheet: &mut Sheet, turn: TurnId, said: Arc<Galley>, (left, middle): (f32, f32)) -> f32 {
    let words = scene.set.words;
    let place = Rect::from_min_max(pos2(left - 8.0, middle - 14.0), pos2(left + said.size().x + 8.0, middle + 14.0));
    let name = format!("{} {}", words.say(CHANGED_FILES), said.text());
    sheet.press(place, name, Look::Bare, Order::Fold(Fold::Files(turn)));
    sheet.mark(Align2::CENTER_CENTER, place.center(), said);
    place.right()
}

/// At the right end of a line, what shows all that the turn changed. When its calls did not say what, all that changed in
/// the folder, if that is known. Says where it begins.
pub fn whole(scene: &Scene, sheet: &mut Sheet, turn: TurnId, edits: &[Edit], (right, middle): (f32, f32)) -> f32 {
    let Scene { set, store, .. } = *scene;
    let project = store.thread(scene.open.thread).and_then(|thread| store.project(thread.project_id?));
    let is_told = are_told(edits);
    if !is_told && !project.is_some_and(|project| project.repository) {
        return right;
    }
    let (name, mark, order) = match (is_told, is_whole(scene, turn)) {
        (true, true) => (HIDE_DIFF, icon::DIFF, Order::Fold(Fold::Diff(turn))),
        (true, false) => (SHOW_DIFF, icon::DIFF, Order::Fold(Fold::Diff(turn))),
        (false, _) => (ALL_CHANGES, icon::PANEL_RIGHT, Order::Panel(Wish::Show(Surface::Changes))),
    };
    let name = set.words.say(name);
    let said = meta(set, name, set.theme.muted);
    let button = Rect::from_min_max(pos2(right - said.size().x - 42.0, middle - 14.0), pos2(right, middle + 14.0));
    sheet.press(button, name, Look::Bare, order);
    sheet.mark(Align2::CENTER_CENTER, pos2(button.left() + 18.0, middle), set.icon(mark, 14.0, set.theme.muted));
    sheet.mark(Align2::LEFT_CENTER, pos2(button.left() + 31.0, middle), said);
    button.left()
}

/// Whether all that a turn changed is open.
fn is_whole(scene: &Scene, turn: TurnId) -> bool {
    scene.folds.contains(&Fold::Diff(turn)) != scene.store.reading.diffs
}

/// The files of a turn that a person wants to see, with what changed in them.
pub fn files(scene: &Scene, turn: TurnId, edits: &[Edit], width: f32) -> Sheet {
    let Scene { set, folds, .. } = *scene;
    let (mut sheet, whole) = (Sheet::default(), is_whole(scene, turn));
    if !whole && !folds.contains(&Fold::Files(turn)) {
        return sheet;
    }
    let folder = scene.store.thread(scene.open.thread).map_or("", |thread| &thread.cwd);
    for edit in edits {
        let open = whole || folds.contains(&Fold::File(edit.from[0]));
        let path = below(folder, &edit.path);
        let mut line = Line::new(set);
        line.add(8.0, diff::tally(set, edit.changed));
        let opens = (!whole).then_some((open, Fold::File(edit.from[0])));
        let said = Theme::text(Face::Text, TEXT_META, set.theme.muted);
        under(&mut sheet, &line.end(icon::FILE, path, said, width, opens), 0.0);
        for card in edit.from.iter().filter(|_| open).filter_map(|from| card(scene, *from, width - CARD)) {
            under(&mut sheet, &card, CARD);
        }
    }
    sheet.size.y += GAP;
    sheet
}

/// A path as the folder it is in knows it. One from elsewhere stays whole.
fn below<'a>(folder: &str, path: &'a str) -> &'a str {
    let ends = ['/', '\\'];
    let rest = path.strip_prefix(folder.trim_end_matches(ends)).filter(|rest| rest.starts_with(ends));
    rest.map_or(path, |rest| rest.trim_start_matches(ends))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_file_of_the_folder_is_named_from_there() {
        assert_eq!(below("/work/app", "/work/app/a.rs"), "a.rs");
        assert_eq!(below(r"C:\work\", r"C:\work\a.rs"), "a.rs");
        assert_eq!(below("/work/app", "/work/app-tests/a.rs"), "/work/app-tests/a.rs");
        assert_eq!(below("/work/app", "a.rs"), "a.rs");
    }
}
