//! What became of what an agent asked: a line with its sign, and the question behind it once it has its answer.

use super::{Laid, Scene};
use crate::{
    app::Order,
    asks,
    decision::Verdict,
    markdown::{self, Tier},
    runs::{self, Fold},
    sheet::{Act, Look, Setter, Sheet},
    store::Message,
    texts::Text,
    theme::{Face, TEXT_META, Theme, icon},
};
use api::{
    messages::Part,
    questions::{QuestionAnswer, told},
};
use egui::{
    Align2, Color32, Galley, Pos2, Rect, pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};
use std::sync::Arc;

const ANSWERED: Text = Text("You answered: {}", "Vous avez répondu\u{a0}: {}");
const FILES: Text = Text("Files given: {}", "Fichiers joints\u{a0}: {}");
const LEFT: f32 = 33.0;

/// Two inks on one line, which ends where its room does.
fn line(set: &Setter, parts: [(&str, Color32); 2], width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::default();
    for (said, ink) in parts {
        job.append(said, 0.0, Theme::text(Face::Text, TEXT_META, ink));
    }
    job.wrap = TextWrapping::truncate_at_width(width);
    set.job(job)
}

/// The sign of what was asked, then the words.
fn row(set: &Setter, (mark, ink): (char, Color32), said: Arc<Galley>) -> Sheet {
    let mut sheet = Sheet::default();
    sheet.mark(Align2::CENTER_CENTER, pos2(15.5, runs::MIDDLE), set.icon(mark, 15.0, ink));
    sheet.text(pos2(LEFT, runs::MIDDLE - said.size().y / 2.0), said);
    sheet.size.y = runs::LINE;
    sheet
}

/// A permission no call stands for: what was decided, and of what.
pub fn permission(set: &Setter, verdict: Verdict, tool: &str, width: f32) -> Sheet {
    let (theme, words) = (set.theme, set.words);
    let (mark, _, ink) = verdict.look(theme);
    let said = words.fill(verdict.receipt(), "");
    let about = crate::decision::unnamed(words, tool);
    row(set, (mark, ink), line(set, [(&said, theme.foreground), (&about, theme.muted)], width - LEFT))
}

/// A question that no longer waits.
pub(super) fn question(scene: &Scene, message: &Message, index: usize, width: f32, laid: &mut Laid) -> Option<Sheet> {
    let (set, theme, words) = (scene.set, scene.set.theme, scene.set.words);
    let part = &message.parts[index];
    let sign = (icon::ASKS, theme.subtle);
    let receipt = asks::decision::receipt(words, part).or_else(|| asks::setting::receipt(words, scene.store, part));
    if let Some((said, more)) = receipt {
        let mut sheet = row(set, sign, line(set, [(&said, theme.foreground), ("", theme.muted)], width - LEFT - 28.0));
        if let Some(more) = more {
            sheet.tool(set, pos2(width - 11.0, runs::MIDDLE), icon::INFO, more, Act::Tells);
        }
        return Some(sheet);
    }
    let Part::Question { text, options, answer: Some(answer), .. } = part else { return None };
    let Some(answer) = answer else {
        let said = words.fill(Verdict::Unanswered.receipt(), told::head(text));
        return Some(row(set, sign, line(set, [(&said, theme.muted), ("", theme.muted)], width - LEFT)));
    };
    let given = given(answer, |id| options.iter().find(|one| one.id == *id).map_or(id, |one| &one.label).into());
    let files = answer.attachments.iter().flatten().filter_map(|file| file.name.clone()).collect::<Vec<_>>().join(", ");
    let files = (!files.is_empty()).then(|| words.fill(FILES, files));
    let fold = Fold::Step((message.head.id, index));
    let open = scene.folds.contains(&fold);
    let short = if given.is_empty() { files.clone().unwrap_or_default() } else { given.clone() };
    let whole = words.fill(ANSWERED, &short);
    let said = line(set, [(&words.fill(ANSWERED, ""), theme.muted), (&short, theme.foreground)], width - LEFT - 28.0);
    let mut sheet = Sheet::default();
    let right = LEFT + said.size().x;
    let place = Rect::from_min_size(Pos2::ZERO, vec2(right + 28.0, runs::LINE));
    sheet.press(place, whole, Look::Bare, Order::Fold(fold));
    sheet.mark(Align2::CENTER_CENTER, pos2(15.5, runs::MIDDLE), set.icon(sign.0, 15.0, sign.1));
    sheet.mark(Align2::LEFT_CENTER, pos2(LEFT, runs::MIDDLE), said);
    let chevron = set.icon(if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT }, 12.0, theme.muted);
    let mut more = Sheet::default();
    more.mark(Align2::CENTER_CENTER, pos2(right + 14.0, runs::MIDDLE), chevron);
    sheet.aside(place, more);
    sheet.size.y = runs::LINE;
    if open {
        let top = sheet.size.y + 4.0;
        let put = |sheet: &mut Sheet, said: &str, face| {
            let said = set.text(said, Theme::text(face, TEXT_META, theme.foreground), width - LEFT);
            sheet.text(pos2(LEFT, sheet.size.y + 4.0), said);
        };
        let told::Told { head, body } = told::cut(text);
        put(&mut sheet, &head, Face::Medium);
        if !body.is_empty() {
            let (from, tier) = (Some((message.head.id, index)), Tier::Plan);
            let told = markdown::Told { from, folds: scene.folds, streams: false, begins: false, tier, files: true };
            let known = laid.prose.entry(index).or_default();
            let body = markdown::answer(set, &body, width - LEFT, theme.foreground, known, Some(&told));
            let top = sheet.size.y + 6.0;
            sheet.place(&body, vec2(LEFT, top));
            sheet.size.y = top + body.size.y + 4.0;
        }
        for said in [Some(&given), files.as_ref()].into_iter().flatten().filter(|said| !said.is_empty()) {
            put(&mut sheet, said, Face::Text);
        }
        let rail = Rect::from_min_max(pos2(15.0, top), pos2(16.0, sheet.size.y + 4.0));
        sheet.fill(rail, 0, theme.border, Color32::TRANSPARENT);
        sheet.size.y += 4.0;
    }
    Some(sheet)
}

/// What was picked, then what was written.
fn given(answer: &QuestionAnswer, label: impl Fn(&String) -> String) -> String {
    let picked = answer.option_ids.iter().map(label).collect::<Vec<_>>().join(", ");
    let written = answer.text.as_deref().unwrap_or_default().trim();
    match (picked.is_empty(), written.is_empty()) {
        (false, false) => format!("{picked}: {written}"),
        (true, _) => written.into(),
        (false, true) => picked,
    }
}
