//! A choice that has a frame of its own in a card: its sign, its name, a switch at its end, and small choices under
//! them.

use super::{Form, switch};
use crate::{
    sheet::{Look, press},
    theme::{Face, RADIUS_MD, RADIUS_SM, TEXT_BODY, TEXT_META, Theme},
};
use egui::{Color32, Rect, Role, Sense, StrokeKind, WidgetInfo, pos2, vec2};

/// Between two of them, and around what is in one.
const APART: f32 = 8.0;
const SIDE: f32 = 16.0;
const OVER: f32 = 14.0;
/// The box of the sign, and what is between it and the name.
const SIGN: f32 = 34.0;
const AFTER: f32 = 14.0;
const SWITCH: f32 = 48.0;
/// A small choice.
const CHIP: f32 = 32.0;
const GAP: f32 = 6.0;

pub struct Tile<'a> {
    pub sign: char,
    pub name: &'a str,
    /// A word after the name.
    pub says: &'a str,
    /// The switch at its end, when it has one.
    pub on: Option<bool>,
}

/// Where a few small choices are in a place, and where what comes after them is.
pub struct Chips {
    at: Vec<Rect>,
    /// From the corner of the place.
    pub after: Rect,
    pub tall: f32,
}

impl Form<'_> {
    /// What names the tiles that come next.
    pub fn above(&mut self, name: &str) {
        let theme = self.view.set.theme;
        let said = self.view.set.line(name, Theme::text(Face::Title, 12.0, theme.muted), self.wide());
        let rect = self.more(20.0 + said.size().y + APART);
        self.read(rect.left_top() + vec2(0.0, 20.0), said, theme.muted);
    }

    /// How wide what is under the name of a tile may be.
    pub fn in_tile(&self) -> f32 {
        self.wide() - 2.0 * SIDE - SIGN - AFTER
    }

    /// One of them, with this much room under its name. Gives that room, and whether the person wants the other.
    pub fn tile(&mut self, tile: Tile, under: f32) -> (Rect, bool) {
        let (set, theme) = (self.view.set, self.view.set.theme);
        let end = if tile.on.is_some() { SWITCH + AFTER } else { 0.0 };
        let badge = set.line(tile.says, Theme::text(Face::Title, 12.0, theme.foreground), 200.0);
        let badged = if tile.says.is_empty() { 0.0 } else { badge.size().x + 22.0 };
        let ink = theme.foreground;
        let room = self.in_tile() - end - badged - self.tips();
        // Where the name has no room before them, its word and its `i` are under it.
        let is_under = room < 120.0;
        let room = if is_under { self.in_tile() - end } else { room };
        let name = set.text(tile.name, Theme::text(Face::Text, TEXT_BODY, ink), room);
        let marks = if is_under { 26.0 } else { 0.0 };
        let head = (name.size().y + marks).max(SIGN);
        let below = if under > 0.0 { under + 12.0 } else { 0.0 };
        let room = self.more(2.0 * OVER + head + below + APART);
        let rect = room.with_max_y(room.bottom() - APART);
        // All of one that only has a switch turns it. The keyboard has the switch.
        let whole = self.ui.interact(rect, self.ui.scope_id().with(("tile", tile.name)), Sense::CLICK);
        let is_lit = tile.on.unwrap_or(true);
        let (ground, edge) = if is_lit { (theme.active, theme.muted) } else { (theme.surface_2, theme.border) };
        self.ui.painter().rect(rect, RADIUS_MD, ground, Theme::hairline(edge), StrokeKind::Inside);
        let middle = rect.top() + OVER + head / 2.0;
        let sign = Rect::from_center_size(pos2(rect.left() + SIDE + SIGN / 2.0, middle), vec2(SIGN, SIGN));
        self.ui.painter().rect(sign, RADIUS_SM, theme.card, Theme::hairline(theme.border), StrokeKind::Inside);
        let drawn = set.icon(tile.sign, 18.0, if is_lit { ink } else { theme.muted });
        self.ui.painter().galley(sign.center() - drawn.size() / 2.0, drawn, ink);
        let left = sign.right() + AFTER;
        let top = middle - (name.size().y + marks) / 2.0;
        // The `i` has air before it, that nothing needs at the start of a line.
        let under = pos2(left - 7.0, top + name.size().y + 15.0);
        let after = if is_under { under } else { pos2(left + name.size().x, middle) };
        self.read(pos2(left, top), name, ink);
        let tips = self.tip(after, tile.name);
        if badged > 0.0 {
            let at = pos2(after.x + tips + 8.0, after.y - badge.size().y / 2.0);
            let ground = Rect::from_min_size(at, badge.size()).expand2(vec2(7.0, 1.0)).translate(vec2(7.0, 0.0));
            self.ui.painter().rect_filled(ground, RADIUS_SM, theme.active);
            self.read(ground.center() - badge.size() / 2.0, badge, ink);
        }
        let turned = tile.on.is_some_and(|on| {
            let center = pos2(rect.right() - SIDE - SWITCH / 2.0, middle);
            switch(self.ui, set, center, tile.name, on) || (below == 0.0 && whole.clicked())
        });
        let place = Rect::from_min_max(pos2(left, rect.top() + OVER + head + 12.0), rect.right_bottom());
        (place.with_max_x(rect.right() - SIDE), turned)
    }

    /// Where small choices go in this width, with something this wide after them.
    pub fn chips_in<T>(&self, wide: f32, all: &[(T, String)], after: f32) -> Chips {
        let ink = Color32::WHITE;
        let size =
            |name: &str| self.view.set.line(name, Theme::text(Face::Text, TEXT_META, ink), 280.0).size().x + 18.0;
        let sizes: Vec<_> = all.iter().map(|(_, name)| size(name)).chain([after]).collect();
        let (mut at, mut left, mut top) = (Vec::with_capacity(sizes.len()), 0.0, 0.0);
        for size in sizes {
            if left > 0.0 && left + size > wide {
                (left, top) = (0.0, top + CHIP + GAP);
            }
            at.push(Rect::from_min_size(pos2(left, top), vec2(size, CHIP)));
            left += size + GAP;
        }
        let after = at.pop().unwrap_or(Rect::ZERO);
        // What comes after may be alone on its row.
        let last = if after.width() > 0.0 { after } else { at.last().copied().unwrap_or(after) };
        Chips { at, after, tall: last.bottom() }
    }

    /// Small choices where [`Form::chips_in`] put them. Gives the one that is pressed.
    pub fn chips<T: Copy + PartialEq>(
        &mut self,
        (place, chips): (Rect, &Chips),
        of: &str,
        all: &[(T, String)],
        at: Option<T>,
    ) -> Option<T> {
        let mut chosen = None;
        for ((one, name), rect) in all.iter().zip(&chips.at) {
            let on = at == Some(*one);
            if self.chip(rect.translate(place.min.to_vec2()), (of, name), on) && !on {
                chosen = Some(*one);
            }
        }
        chosen
    }

    /// One of them. `of` tells it from the same one of another line.
    pub fn chip(&mut self, place: Rect, (of, name): (&str, &str), on: bool) -> bool {
        let theme = self.view.set.theme;
        let (ground, edge) = if on { (theme.active, theme.muted) } else { (theme.surface_2, theme.border) };
        self.ui.painter().rect(place, RADIUS_SM, ground, Theme::hairline(edge), StrokeKind::Inside);
        let whole = if of.is_empty() { name.into() } else { self.view.set.words.set_to(of, name) };
        let look = if on { Look::Drawn } else { Look::Bare };
        let pressed = press(self.ui, self.ui.scope_id().with(("chip", of, name)), place, &whole, look, theme);
        pressed.widget_info(|| WidgetInfo::selected(Role::Button, self.ui.is_enabled(), on, &whole));
        let ink = if on || pressed.hovered() { theme.foreground } else { theme.muted };
        let said = self.view.set.line(name, Theme::text(Face::Text, TEXT_META, ink), place.width());
        self.ui.painter().galley(place.center() - said.size() / 2.0, said, ink);
        pressed.clicked()
    }

    /// Small choices of one width that take all of theirs, or two on a row where they have less room than that.
    pub fn spread<T: Copy + PartialEq>(&mut self, all: &[(T, String)], at: T) -> Option<T> {
        let across = if self.wide() < 420.0 { 2 } else { all.len().max(1) };
        let rows = all.len().div_ceil(across) as f32;
        let rect = self.more(24.0 + rows * (CHIP + GAP) - GAP);
        let wide = (rect.width() - GAP * (across - 1) as f32) / across as f32;
        let mut chosen = None;
        for (nth, (one, name)) in all.iter().enumerate() {
            let corner = vec2((nth % across) as f32 * (wide + GAP), (nth / across) as f32 * (CHIP + GAP) + 12.0);
            let place = Rect::from_min_size(rect.min + corner, vec2(wide, CHIP));
            if self.chip(place, ("", name), *one == at) && *one != at {
                chosen = Some(*one);
            }
        }
        chosen
    }
}
