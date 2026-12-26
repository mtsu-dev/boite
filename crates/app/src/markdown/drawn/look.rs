//! How the drawn blocks look.

use super::{super::words::inline, Item, Kind};
use crate::{
    sheet::{Setter, Sheet},
    texts::Text,
    theme::{Face, LEADING_READING, RADIUS_MD, TEXT_META, TEXT_READING, Theme},
};
use egui::{Align2, Color32, Pos2, Rect, Vec2, pos2, vec2};

pub const UNASKED: Text = Text("Choices you didn't ask for", "Choix que vous n'avez pas demandés");
const SMALL: f32 = 12.0;
const GAP: f32 = 8.0;
/// The widest the value of a bar is.
const VALUE: f32 = 116.0;

/// Draws the items of a block in this width.
pub fn draw(set: &Setter, kind: Kind, items: &[Item], width: f32) -> Sheet {
    match kind {
        Kind::Steps => steps(set, items, width),
        Kind::Options => cards(set, items, width, 240.0, |item, room| body(set, item, room)),
        Kind::Stats => cards(set, items, width, 140.0, |item, room| stat(set, item, room)),
        Kind::Bars => bars(set, items, width),
        Kind::Decisions => {
            let mut sheet = Sheet::default();
            let title = Theme::text(Face::Text, TEXT_META, set.theme.subtle);
            sheet.text(Pos2::ZERO, set.text(set.words.say(UNASKED), title, width));
            for item in items {
                let top = sheet.size.y + 4.0;
                sheet.place(&body(set, item, width), vec2(0.0, top));
            }
            sheet
        }
    }
}

/// The name of an item, and what is said of it under.
fn body(set: &Setter, item: &Item, width: f32) -> Sheet {
    let face = if item.is_apart { Face::Title } else { Face::Medium };
    let mut sheet = inline(set, &item.title, width, (face, TEXT_READING, LEADING_READING), set.theme.foreground);
    if !item.detail.is_empty() {
        let detail = inline(set, &item.detail, width, (Face::Text, TEXT_META, 22.0), set.theme.muted);
        let top = sheet.size.y;
        sheet.place(&detail, vec2(0.0, top));
    }
    sheet
}

fn steps(set: &Setter, items: &[Item], width: f32) -> Sheet {
    const MARK: f32 = 24.0;
    let theme = set.theme;
    let mut sheet = Sheet::default();
    for (number, item) in items.iter().enumerate() {
        let top = if number == 0 { 0.0 } else { sheet.size.y + 14.0 };
        let mark = Rect::from_min_size(pos2(0.0, top + 1.0), Vec2::splat(MARK));
        let body = body(set, item, width - MARK - 12.0);
        let (fill, edge, ink) = if item.is_apart {
            (theme.accent, theme.accent, theme.accent_ink)
        } else {
            (theme.surface_3, theme.border, theme.foreground)
        };
        if number + 1 < items.len() {
            let end = top + body.size.y.max(MARK) + 11.0;
            let line = Rect::from_min_max(pos2(12.0, mark.bottom() + 4.0), pos2(13.0, end));
            sheet.fill(line, 0, theme.border, Color32::TRANSPARENT);
        }
        sheet.fill(mark, 12, fill, edge);
        let number = set.line((number + 1).to_string(), Theme::text(Face::MonoBold, SMALL, ink), MARK);
        sheet.mark(Align2::CENTER_CENTER, mark.center(), number);
        sheet.place(&body, vec2(MARK + 12.0, top));
        sheet.size.y = sheet.size.y.max(top + body.size.y);
    }
    sheet
}

fn stat(set: &Setter, item: &Item, width: f32) -> Sheet {
    let theme = set.theme;
    let mut sheet = inline(set, &item.title, width, (Face::Text, SMALL, 17.0), theme.muted);
    let value = inline(set, &item.value, width, (Face::Title, 18.0, 24.0), theme.foreground);
    sheet.place(&value, vec2(0.0, sheet.size.y + 2.0));
    if !item.detail.is_empty() {
        let detail = inline(set, &item.detail, width, (Face::Text, SMALL, 17.0), theme.muted);
        sheet.place(&detail, vec2(0.0, sheet.size.y + 2.0));
    }
    sheet
}

/// As many cards beside each other as there is room for, those of a row as high as the highest.
fn cards(set: &Setter, items: &[Item], width: f32, least: f32, inside: impl Fn(&Item, f32) -> Sheet) -> Sheet {
    const PAD: Vec2 = vec2(12.0, 10.0);
    let theme = set.theme;
    let beside = (((width + GAP) / (least + GAP)) as usize).clamp(1, items.len());
    let wide = (width - GAP * (beside - 1) as f32) / beside as f32;
    let mut sheet = Sheet::default();
    for row in items.chunks(beside) {
        let top = if sheet.size.y > 0.0 { sheet.size.y + GAP } else { 0.0 };
        let said: Vec<_> = row.iter().map(|item| inside(item, wide - PAD.x * 2.0)).collect();
        let height = said.iter().map(|one| one.size.y).fold(0.0, f32::max) + PAD.y * 2.0;
        for (column, (item, said)) in row.iter().zip(&said).enumerate() {
            let place = Rect::from_min_size(pos2(column as f32 * (wide + GAP), top), vec2(wide, height));
            let (fill, edge) =
                if item.is_apart { (theme.accent_soft, theme.accent) } else { (theme.card, theme.border) };
            sheet.fill(place, RADIUS_MD, fill, edge);
            sheet.place(said, place.min.to_vec2() + PAD);
        }
    }
    sheet
}

fn bars(set: &Setter, items: &[Item], width: f32) -> Sheet {
    let theme = set.theme;
    let mono = |ink| Theme::text(Face::Mono, TEXT_META, ink);
    let values: Vec<_> = items.iter().map(|item| set.line(&item.value, mono(theme.foreground), VALUE)).collect();
    let end = width - values.iter().map(|value| value.size().x).fold(0.0, f32::max) - 12.0;
    let left = (width * 0.28).floor() + 12.0;
    let apart = items.iter().any(|item| item.is_apart);
    let mut sheet = Sheet::default();
    for (item, value) in items.iter().zip(values) {
        let top = if sheet.size.y > 0.0 { sheet.size.y + 10.0 } else { 0.0 };
        let face = if item.is_apart { Face::Title } else { Face::Text };
        let label = inline(set, &item.title, left - 12.0, (face, TEXT_META, 20.0), theme.foreground);
        let middle = top + label.size.y / 2.0;
        let track = Rect::from_min_max(pos2(left, middle - 4.0), pos2(end.max(left + 20.0), middle + 4.0));
        sheet.fill(track, 4, theme.surface_3, Color32::TRANSPARENT);
        if item.share > 0.0 {
            // Too small to see is not nothing.
            let long = (track.width() * item.share).max(2.0);
            let ink = if apart && !item.is_apart { theme.faint } else { theme.accent };
            sheet.fill(track.with_max_x(track.left() + long), 4, ink, Color32::TRANSPARENT);
        }
        sheet.mark(Align2::RIGHT_CENTER, pos2(width, middle), value);
        sheet.place(&label, vec2(0.0, top));
        if !item.detail.is_empty() {
            let note = inline(set, &item.detail, width - left, (Face::Text, SMALL, 17.0), theme.muted);
            sheet.place(&note, vec2(left, top + label.size.y + 2.0));
        }
    }
    sheet.size.x = width;
    sheet
}
