//! The ways to answer at the foot of a card: on one row, or on several where the card is too narrow for them.

use super::permission::Choice;
use crate::{
    sheet::{Look, Setter, Sheet},
    theme::{Face, Theme, pad},
};
use egui::{Align2, Color32, Galley, Rect, pos2, vec2};
use std::sync::Arc;

const TALL: f32 = 30.0;
const GAP: f32 = 8.0;
/// Between what a card says and them.
const OVER: f32 = 12.0;
/// A longer name is cut.
const NAME: f32 = 200.0;
const SIGN: f32 = 14.0;

struct Way {
    choice: Choice,
    said: Arc<Galley>,
    sign: Option<Arc<Galley>>,
    wide: f32,
}

/// The buttons of a card, each on its row.
pub struct Rows(Vec<Vec<Way>>);

impl Rows {
    /// The `choices` come as they are read, and each row takes those that it has room for.
    pub fn of(set: &Setter, choices: impl IntoIterator<Item = Choice>, room: f32) -> Self {
        let (mut rows, mut left) = (vec![Vec::new()], room);
        for choice in choices {
            let ink = if choice.look == Look::Primary { set.theme.accent_ink } else { set.theme.muted };
            let said = set.line(&*choice.name, Theme::text(Face::Text, 14.0, ink), NAME);
            let sign = choice.sign.map(|sign| set.icon(sign, SIGN, ink));
            let wide = said.size().x + 26.0 + if sign.is_some() { SIGN + 6.0 } else { 0.0 };
            if wide > left && rows.last().is_some_and(|row| !row.is_empty()) {
                rows.push(Vec::new());
                left = room;
            }
            left -= wide + GAP;
            if let Some(row) = rows.last_mut() {
                row.push(Way { choice, said, sign, wide });
            }
        }
        Self(rows)
    }

    /// How much higher a card is than with one row.
    pub fn more(&self) -> f32 {
        (self.0.len() - 1) as f32 * (TALL + GAP)
    }

    /// Ends a card at the head of the box with them, under what ends at `top`: a line parts them from what is written.
    pub fn end(self, sheet: &mut Sheet, set: &Setter, width: f32, top: f32) {
        let middle = top + OVER + TALL / 2.0;
        let foot = middle + TALL / 2.0 + self.more() + pad::IN;
        self.put(sheet, width - pad::IN, middle);
        let line = Rect::from_min_size(pos2(pad::IN, foot), vec2(width - 2.0 * pad::IN, 1.0));
        sheet.fill(line, 0, set.theme.border, Color32::TRANSPARENT);
    }

    /// Puts them in the card: each row ends at `right`, and the middle of the first is there.
    pub fn put(self, sheet: &mut Sheet, right: f32, mut middle: f32) {
        for row in self.0 {
            let whole = row.iter().map(|way| way.wide + GAP).sum::<f32>() - GAP;
            let mut left = right - whole;
            for Way { choice, said, sign, wide } in row {
                let rect = Rect::from_min_size(pos2(left, middle - TALL / 2.0), vec2(wide, TALL));
                sheet.press(rect, choice.whole, choice.look, choice.order);
                sheet.hint(&choice.hint);
                if let Some(sign) = sign {
                    sheet.mark(Align2::CENTER_CENTER, pos2(left + 13.0 + SIGN / 2.0, middle), sign);
                }
                sheet.mark(Align2::RIGHT_CENTER, pos2(rect.right() - 13.0, middle), said);
                left = rect.right() + GAP;
            }
            middle += TALL + GAP;
        }
    }
}
