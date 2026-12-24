//! What a turn changed: how many lines at the end of its last run, and the files under it once a person asks.

use crate::{
    app::Order,
    diff,
    runs::{CARD, Fold, GAP, LINE, Line, MIDDLE, card, under},
    said::Scene,
    sheet::{Look, Sheet, meta},
    store::Conversation,
    texts::Text,
    theme::{Face, TEXT_META, Theme, icon},
    tool,
    work::Source,
};
use api::{
    TurnId,
    messages::{Part, ToolStatus},
    steps::Deed,
};
use egui::{Align2, Rect, pos2};

const SHOW_DIFF: Text = Text("Show diff", "Voir le diff");
const HIDE_DIFF: Text = Text("Hide diff", "Masquer le diff");
const CHANGED_FILES: Text = Text("Changed files", "Fichiers modifiés");

/// A file a turn changed: how many lines came and went, and the calls that did it.
pub struct Edit<'a> {
    path: &'a str,
    changed: (usize, usize),
    from: Vec<Source>,
}

/// What a turn changed, and where it did last.
pub fn of<'a>(scene: &Scene<'a>, turn: TurnId) -> (Vec<Edit<'a>>, Option<Source>) {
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
                edits.push(Edit { path, changed: (0, 0), from: Vec::new() });
                edits.len() - 1
            });
            edits[at].changed = (edits[at].changed.0 + come, edits[at].changed.1 + gone);
            edits[at].from.push((message.head.id, index));
        }
    }
    (edits, last)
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
        Fold::Run(_) | Fold::Files(_) | Fold::Team(_) => return Vec::new(),
    };
    let messages = open.messages.iter().filter(|message| message.head.turn_id == turn);
    let parts =
        messages.flat_map(|message| (0..).zip(&message.parts).map(|(index, part)| ((message.head.id, index), part)));
    let edits = parts.filter(|(_, part)| matches!(part, Part::Tool(call) if tool::deed(call) == Deed::Edit));
    edits.map(|(from, _)| from).collect()
}

/// At the right end of a line, how much the turn changed, and under it the files a person wants to see.
pub fn show(scene: &Scene, sheet: &mut Sheet, turn: TurnId, edits: &[Edit], width: f32) {
    let Scene { set, folds, .. } = *scene;
    let (theme, words) = (set.theme, set.words);
    let whole = folds.contains(&Fold::Diff(turn));
    let name = if whole { words.say(HIDE_DIFF) } else { words.say(SHOW_DIFF) };
    let said = meta(set, name, theme.muted);
    let button = Rect::from_min_max(pos2(width - said.size().x - 42.0, 1.0), pos2(width, LINE - 1.0));
    sheet.press(button, name, Look::Bare, Order::Fold(Fold::Diff(turn)));
    sheet.mark(Align2::CENTER_CENTER, pos2(button.left() + 18.0, MIDDLE), set.icon(icon::DIFF, 14.0, theme.muted));
    sheet.mark(Align2::LEFT_CENTER, pos2(button.left() + 31.0, MIDDLE), said);
    let all = edits.iter().fold((0, 0), |all, edit| (all.0 + edit.changed.0, all.1 + edit.changed.1));
    let all = diff::tally(set, all);
    let place =
        Rect::from_min_max(pos2(button.left() - all.size().x - 17.0, 1.0), pos2(button.left() - 1.0, LINE - 1.0));
    sheet.press(
        place,
        format!("{} {}", words.say(CHANGED_FILES), all.text()),
        Look::Bare,
        Order::Fold(Fold::Files(turn)),
    );
    sheet.mark(Align2::CENTER_CENTER, place.center(), all);
    if !whole && !folds.contains(&Fold::Files(turn)) {
        return;
    }
    let folder = scene.store.thread(scene.open.thread).map_or("", |thread| &thread.cwd);
    for edit in edits {
        let open = whole || folds.contains(&Fold::File(edit.from[0]));
        let path = below(folder, edit.path);
        let mut line = Line::new(set);
        line.add(8.0, diff::tally(set, edit.changed));
        let opens = (!whole).then_some((open, Fold::File(edit.from[0])));
        under(sheet, &line.end(icon::FILE, path, Theme::text(Face::Text, TEXT_META, theme.muted), width, opens), 0.0);
        for card in edit.from.iter().filter(|_| open).filter_map(|from| card(scene, *from, width - CARD)) {
            under(sheet, &card, CARD);
        }
    }
    sheet.size.y += GAP;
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
