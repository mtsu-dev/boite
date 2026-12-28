//! What a card holds under a title that opens it, and what has a frame of its own there.

use super::Form;
use crate::theme::{Face, RADIUS_MD, TEXT_META, Theme};
use egui::{Color32, Pos2, Rect, StrokeKind, pos2, vec2};

/// Between two frames.
const APART: f32 = 8.0;

impl Form<'_> {
    /// A title that opens what is under it, with a word in a mark after it. Says whether it is open.
    pub fn group(&mut self, name: &str, mark: &str) -> bool {
        let (set, theme) = (self.view.set, self.view.set.theme);
        let rect = self.room(46.0);
        let open = self.opens(("rest", name), rect, name);
        let said = set.line(name, Theme::text(Face::Title, TEXT_META, theme.foreground), rect.width() - 40.0);
        let end = pos2(rect.left() + said.size().x + 8.0, rect.center().y);
        self.ui.painter().galley(rect.left_center() - vec2(0.0, said.size().y / 2.0), said, theme.foreground);
        self.mark(end, mark, (theme.accent_soft, theme.accent_text));
        open
    }

    /// A word on a ground as round as it is tall, which begins there. Says where it ends.
    pub fn mark(&mut self, left: Pos2, text: &str, (ground, ink): (Color32, Color32)) -> f32 {
        if text.is_empty() {
            return left.x;
        }
        let said = self.view.set.line(text, Theme::text(Face::Medium, 12.0, ink), 240.0);
        let size = said.size() + vec2(16.0, 2.0);
        let place = Rect::from_min_size(left - vec2(0.0, size.y / 2.0), size);
        self.ui.painter().rect_filled(place, size.y / 2.0, ground);
        self.read(place.min + vec2(8.0, 1.0), said, ink);
        place.right()
    }

    /// The room of a frame this tall, and the frame, when it is near enough to be seen soon. One that `stands_out` has
    /// a stroke at its beginning.
    pub fn frame(&mut self, tall: f32, stands_out: bool) -> Option<Rect> {
        let theme = self.view.set.theme;
        let room = self.more(tall + APART);
        let rect = room.with_max_y(room.bottom() - APART);
        if !self.is_near(rect) {
            return None;
        }
        self.ui.painter().rect(rect, RADIUS_MD, theme.surface_2, Theme::hairline(theme.border), StrokeKind::Inside);
        if stands_out {
            let stroke = rect.with_max_x(rect.left() + 3.0).shrink2(vec2(0.0, RADIUS_MD as f32 / 2.0));
            self.ui.painter().rect_filled(stroke, 1.5, theme.accent);
        }
        Some(rect)
    }
}

impl Form<'_> {
    /// A line of a long list that opens what is known of one, known by `of`. One that is `wrong` says so at its end.
    pub fn entry(&mut self, of: &str, (sign, name): (char, &str), wrong: bool) -> bool {
        let (set, theme) = (self.view.set, self.view.set.theme);
        let rect = self.room(52.0);
        if !self.is_near(rect) {
            let id = self.ui.scope_id().with(("entry", of));
            return self.ui.data(|data| data.get_temp(id)).unwrap_or_default();
        }
        let open = self.opens(("entry", of), rect, name);
        let sign = set.icon(sign, 17.0, theme.muted);
        self.ui.painter().galley(rect.left_center() + vec2(4.0, -sign.size().y / 2.0), sign, theme.muted);
        let said = set.line(name, Theme::text(Face::Text, TEXT_META, theme.foreground), rect.width() - 96.0);
        self.ui.painter().galley(rect.left_center() + vec2(33.0, -said.size().y / 2.0), said, theme.foreground);
        if wrong {
            let mark = set.line("!", Theme::text(Face::Title, TEXT_META, theme.danger), 20.0);
            self.ui.painter().galley(rect.right_center() - vec2(44.0, mark.size().y / 2.0), mark, theme.danger);
        }
        open
    }
}
