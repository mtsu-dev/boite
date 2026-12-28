//! The numbers of the first conversations of the list, which stand on their rows as long as Alt is held.

use super::Sidebar;
use crate::{
    app::{Seat, View},
    theme::{Face, RADIUS_SM, Theme},
};
use api::ThreadId;
use egui::{Context, Rect, Ui, Vec2, pos2};

type Of = (Seat, ThreadId);

const MOST: usize = 9;
const SIZE: f32 = 12.0;

impl Sidebar {
    /// What the numbers stand for from now on. It does not change under the hand: with a row that comes or goes while
    /// Alt is held, the others keep theirs, and that of one that went is for nothing.
    pub fn numbers(&self, ctx: &Context, view: &View) -> Vec<Option<Of>> {
        // With Ctrl it writes, on many keyboards.
        if !ctx.input(|input| input.modifiers.alt && !input.modifiers.ctrl && !input.modifiers.command) {
            return Vec::new();
        }
        let rows = self.rows(view);
        if self.numbered.is_empty() {
            return rows.into_iter().take(MOST).map(Some).collect();
        }
        self.numbered.iter().map(|one| one.filter(|one| rows.contains(one))).collect()
    }

    /// The conversation that a number opens.
    pub fn at(&self, view: &View, number: usize) -> Option<Of> {
        let nth = number.checked_sub(1)?;
        if self.numbered.is_empty() { self.rows(view).get(nth).copied() } else { *self.numbered.get(nth)? }
    }

    /// Its number, in the place of the mark of its provider.
    pub(super) fn number(&self, ui: &Ui, view: &View, of: Of, row: Rect, tall: bool) {
        let Some(nth) = self.numbered.iter().position(|one| *one == Some(of)) else { return };
        let (set, theme) = (view.set, view.set.theme);
        let center = pos2(row.left() + 14.0, row.top() + if tall { 22.0 } else { 19.0 });
        ui.painter().rect_filled(Rect::from_center_size(center, Vec2::splat(18.0)), RADIUS_SM, theme.accent);
        let said = set.line((nth + 1).to_string(), Theme::text(Face::Mono, SIZE, theme.accent_ink), f32::INFINITY);
        ui.painter().galley(center - said.size() / 2.0, said, theme.accent_ink);
    }
}
