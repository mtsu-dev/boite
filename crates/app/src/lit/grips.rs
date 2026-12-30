//! What a finger takes to move an end of the words that it lit: a grip under the first letter, and one under the last.

use super::{Lit, Unit};
use crate::theme::Theme;
use egui::{Context, Pos2, Rect, Stroke, Vec2, text::CCursor, vec2};

/// How large one is, and how far from its middle a finger still has it.
const ROUND: f32 = 7.0;
const NEAR: f32 = 24.0;

/// The middle of the grip that hangs under an end.
fn middle(end: Rect) -> Pos2 {
    end.center_bottom() + vec2(0.0, ROUND - 1.0)
}

impl Lit {
    /// Where the lit words begin and where they end, each as the height of its letter. One that is out of view is none.
    fn each(&self) -> [Option<Rect>; 2] {
        let lit = self.lit();
        let Some(held) = &self.held else { return [None; 2] };
        let [from, to] = held.range();
        let place = |last: bool| {
            let spot = if last { to } else { from };
            let (line, first, end) = lit.iter().find(|(line, ..)| line.spot(0).line(&spot).is_eq())?;
            let cursor = CCursor { prefer_next_row: !last, ..CCursor::new(if last { *end } else { *first }) };
            let rect = line.galley.pos_from_cursor(cursor).translate(line.at.to_vec2());
            (line.can() && line.clip.y_range().contains(rect.center().y)).then_some(rect)
        };
        [place(false), place(true)]
    }

    /// The words and their grips, or only the finger while no end is in view: a menu hides none of it.
    pub(super) fn around(&self, at: Pos2) -> Rect {
        let grip = |end: Rect| Rect::from_center_size(middle(end), Vec2::splat(2.0 * ROUND)).union(end);
        let ends = self.each().into_iter().flatten().map(grip);
        ends.reduce(Rect::union).unwrap_or(Rect::from_pos(at))
    }

    /// Takes the grip that is there, if one is. From here on the finger moves that end, and the other stays.
    pub(super) fn grip(&mut self, at: Pos2) -> bool {
        let ends = self.each();
        let Some(held) = self.held.as_mut().filter(|held| held.touched) else { return false };
        let far = |end: &Rect| middle(*end).distance(at);
        let near = ends.iter().enumerate().filter_map(|(nth, end)| Some((nth, (*end)?)));
        let near = near.filter(|(_, end)| far(end) < NEAR).min_by(|(_, a), (_, b)| far(a).total_cmp(&far(b)));
        let Some((nth, end)) = near else { return false };
        let range = held.range();
        (held.from, held.to) = ([range[1 - nth]; 2], [range[nth]; 2]);
        (held.unit, held.pressed, held.moved) = (Unit::Letter, Some(at), false);
        held.off = end.center() - at;
        true
    }

    pub(super) fn grips(&self, ctx: &Context) {
        let Some(held) = self.held.as_ref().filter(|held| held.touched && !held.is_empty()) else { return };
        let ink = Theme::of(ctx).accent;
        let painter = ctx.layer_painter(held.layer);
        for end in self.each().into_iter().flatten() {
            painter.vline(end.center().x, end.y_range(), Stroke::new(2.0, ink));
            painter.circle_filled(middle(end), ROUND, ink);
        }
    }
}
