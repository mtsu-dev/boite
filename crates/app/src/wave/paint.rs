//! How the bars of a wave are painted.

use super::{Bar, mark::Shape};
use crate::theme::Theme;
use egui::{Color32, Painter, Pos2, Rect, Stroke, emath::GuiRounding, epaint::RectShape, pos2, vec2};

impl Bar {
    /// Calm at rest, 0, and with all its ink, 1, at work or where somebody points. What is broken or waits is never calm.
    fn ink(&self, theme: &Theme, lit: f32) -> Color32 {
        let (rest, work) = match self.mark.shape {
            Shape::Think | Shape::Thread => (theme.wave_think, theme.wave_think),
            Shape::Read | Shape::Answered => (theme.wave_read, theme.wave_read),
            Shape::Edit => (theme.rest_edit, theme.wave_edit),
            Shape::Run | Shape::Repaired => (theme.wave_read, theme.foreground),
            Shape::Broken => (theme.danger, theme.danger),
            Shape::Waiting => (theme.live, theme.live),
        };
        rest.lerp_to_gamma(work, lit)
    }

    /// `middle` is that of the left edge of the wave, on a whole pixel. How high it is always is in whole pixels, and where it
    /// is too, but on its way: it would go by jerks.
    fn paint(&self, painter: &Painter, middle: Pos2, ink: Color32, still: bool) {
        let scale = painter.pixels_per_point();
        let whole = |points: f32| points.round_to_pixels(scale);
        let centre = middle + vec2(self.x + self.width / 2.0, 0.0);
        let rect = Rect::from_center_size(centre, vec2(self.width, self.height));
        let across = if still { rect.round_to_pixels(scale).x_range() } else { rect.x_range() };
        let rect = Rect::from_x_y_ranges(across, whole(rect.top())..=whole(rect.bottom()));
        if rect.height() <= 0.0 {
            return;
        }
        let fill = |from: f32, to: f32| {
            let part = Rect::from_min_max(pos2(rect.left(), from), pos2(rect.right(), to));
            painter.add(RectShape::filled(part, 255, ink).with_round_to_pixels(false));
        };
        let pixel = 1.0 / scale;
        let gap = whole(rect.height() / 9.0).max(pixel);
        let half = whole((rect.height() - gap) / 2.0);
        match self.mark.shape {
            Shape::Thread => fill(rect.top(), rect.top() + pixel),
            Shape::Waiting => _ = painter.circle_filled(centre, self.height / 2.0, ink),
            Shape::Answered => {
                painter.circle_stroke(centre, (self.height / 2.0 - 0.75).max(0.0), Stroke::new(1.5, ink));
            }
            Shape::Run if half >= 2.0 => {
                fill(rect.top(), rect.top() + half);
                fill(rect.bottom() - half, rect.bottom());
            }
            Shape::Repaired | Shape::Broken => {
                fill(rect.top(), rect.bottom() - rect.width() - gap);
                fill(rect.bottom() - rect.width(), rect.bottom());
            }
            _ => fill(rect.top(), rect.bottom()),
        }
    }
}

/// How a wave is seen: how much of its ink it has, the step somebody points at, which has all of it, and whether it is still.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub lit: f32,
    pub step: Option<usize>,
    pub still: bool,
}

/// Draws a wave from the left of a place, around its middle.
pub fn paint(painter: &Painter, theme: &Theme, place: Rect, bars: &[Bar], look: Look) {
    let middle = place.left_center().round_to_pixels(painter.pixels_per_point());
    for bar in bars {
        let lit = if look.step == Some(bar.mark.step) { 1.0 } else { look.lit };
        bar.paint(painter, middle, bar.ink(theme, lit), look.still);
    }
}
