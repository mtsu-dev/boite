//! The title over cards, and cards side by side, of one height on a row.

use super::{Form, PAD, WIDE, card, stay};
use crate::{
    sheet::icon_button,
    theme::{Face, RADIUS_MD, TEXT_BODY, TEXT_TITLE, Theme, icon},
};
use egui::{Rect, Sense, Shape, StrokeKind, UiBuilder, epaint::RectShape, pos2, vec2};
use std::mem;

/// The air between two of them.
const GAP: f32 = 12.0;
/// The same in a card.
const FRAMED: f32 = 8.0;

impl Form<'_> {
    /// The title of what comes next. Gives its line, whose end may have a button.
    pub fn head(&mut self, title: &str) -> Rect {
        let set = self.view.set;
        // A card leaves more room under it than the next title wants over its own.
        self.ui.add_space(if mem::take(&mut self.titled) { 7.0 } else { -1.0 });
        let said = set.line(title, Theme::text(Face::Title, TEXT_TITLE, set.theme.foreground), WIDE);
        let after = PAD + said.size().x;
        let head = self.words(said, PAD);
        stay::mark(self.ui, ("head", title), head.top());
        let tips = self.tip(pos2(head.left() + after, head.center().y), title);
        if mem::take(&mut self.lives) {
            let at = pos2(head.left() + after + tips + 11.5, head.center().y);
            self.ui.painter().circle_filled(at, 3.5, set.theme.success);
        }
        if self.goal.take_if(|goal| *goal == title).is_some() {
            self.ui.scroll_to_rect(head.expand(12.0), Some(egui::Align::TOP));
        }
        if let Some((name, order)) = self.again.take() {
            let end = head.right_center() - vec2(PAD, 0.0);
            if icon_button(self.ui, set, end, icon::REFRESH, 14.0, name, true) {
                self.orders.push(order);
            }
        }
        self.ui.add_space(9.0);
        head
    }

    /// The title of a card in the card itself, over its first line. Gives its line, whose end may have a button.
    pub fn heading(&mut self, title: &str) -> Rect {
        let set = self.view.set;
        let rect = self.top(50.0);
        stay::mark(self.ui, ("head", title), rect.top());
        let said = set.line(title, Theme::text(Face::Title, TEXT_BODY, set.theme.foreground), rect.width() / 2.0);
        let end = pos2(rect.left() + said.size().x, rect.center().y);
        self.read(rect.left_center() - vec2(0.0, said.size().y / 2.0), said, set.theme.foreground);
        self.tip(end, title);
        if self.goal.take_if(|goal| *goal == title).is_some() {
            self.ui.scroll_to_rect(rect.expand(12.0), Some(egui::Align::TOP));
        }
        rect
    }

    /// Cards of one height side by side, as many on a row as have room for `least`, and at most that many. One that is
    /// alone on the last row takes all of it when `fills`. Gives where each is.
    pub fn cells(
        &mut self,
        count: usize,
        (least, most, fills): (f32, usize, bool),
        mut inside: impl FnMut(&mut Form, usize),
    ) -> Vec<Rect> {
        let (theme, all) = (self.view.set.theme, self.ui.available_width());
        let framed = mem::take(&mut self.framed);
        let gap = if framed { FRAMED } else { GAP };
        let across = (((all + gap) / (least + gap)) as usize).clamp(1, most);
        let wide = (all - gap * (across - 1) as f32) / across as f32;
        let mut places: Vec<Rect> = Vec::with_capacity(count);
        for row in (0..count).collect::<Vec<_>>().chunks(across) {
            let top = self.ui.cursor().min;
            let wide = if fills && row.len() == 1 { all } else { wide };
            let grounds: Vec<_> = row.iter().map(|_| self.ui.painter().add(Shape::Noop)).collect();
            let mut bottom = top.y;
            for (nth, cell) in row.iter().enumerate() {
                let at = top + vec2(nth as f32 * (wide + gap), 0.0);
                let place = Rect::from_min_size(at, vec2(wide, f32::INFINITY));
                let mut ui = self.ui.new_child(UiBuilder::new().max_rect(place).id_salt(("cell", cell)));
                inside(&mut Form::new(&mut ui, self.view, (self.written, self.orders), true), *cell);
                bottom = bottom.max(ui.cursor().top());
            }
            let room = self.ui.allocate_exact_size(vec2(all, bottom - top.y), Sense::hover()).0;
            for (nth, ground) in grounds.into_iter().enumerate() {
                let place =
                    Rect::from_min_size(room.min + vec2(nth as f32 * (wide + gap), 0.0), vec2(wide, room.height()));
                let shape = if framed {
                    let line = Theme::hairline(theme.border);
                    RectShape::stroke(place, RADIUS_MD, line, StrokeKind::Inside)
                } else {
                    card(theme, place)
                };
                self.ui.painter().set(ground, shape);
                places.push(place);
            }
            self.ui.add_space(gap);
        }
        places
    }
}
