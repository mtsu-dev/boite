//! The small drawing over a way to sign in: a page and who one is, or a terminal.

use crate::theme::Theme;
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, epaint::RectShape, vec2};

/// Its size on the page it was drawn on, and here.
const PAPER: Vec2 = vec2(138.0, 100.0);
pub const TALL: f32 = PAPER.y * SCALE;
const SCALE: f32 = 124.0 / PAPER.x;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Art {
    Page,
    Terminal,
    /// The terminal of an organization.
    Work,
}

struct Pen<'a> {
    painter: &'a Painter,
    from: Pos2,
}

impl Pen<'_> {
    fn at(&self, x: f32, y: f32) -> Pos2 {
        self.from + vec2(x, y) * SCALE
    }

    fn line(&self, points: &[(f32, f32)], wide: f32, ink: Color32) {
        let stroke = Stroke::new(wide * SCALE, ink);
        self.painter.add(Shape::line(points.iter().map(|(x, y)| self.at(*x, *y)).collect(), stroke));
        for end in [points.first(), points.last()].into_iter().flatten() {
            self.painter.circle_filled(self.at(end.0, end.1), wide * SCALE / 2.0, ink);
        }
    }

    fn sheet(&self, (x, y, wide, tall): (f32, f32, f32, f32), round: f32, fill: Color32, ink: Color32, turn: f32) {
        let place = Rect::from_min_size(self.at(x, y), vec2(wide, tall) * SCALE);
        let shape = RectShape::new(place, round * SCALE, fill, Stroke::new(2.1 * SCALE, ink), StrokeKind::Middle);
        self.painter.add(shape.with_angle(turn.to_radians()));
    }

    fn disc(&self, x: f32, y: f32, radius: f32, fill: Color32, ink: Color32) {
        self.painter.circle(self.at(x, y), radius * SCALE, fill, Stroke::new(2.1 * SCALE, ink));
    }
}

/// Draws one from its left top corner.
pub fn draw(painter: &Painter, theme: &Theme, from: Pos2, art: Art) {
    let pen = Pen { painter, from };
    let (ink, accent) = (theme.foreground, theme.accent);
    let paper = theme.surface_2;
    let tint = paper.lerp_to_gamma(accent, 0.2);
    pen.sheet((10.0, 15.0, 97.0, 67.0), 10.0, accent, ink, -7.0);
    let is_page = art == Art::Page;
    let (ground, over) = if is_page { (paper, ink) } else { (ink, paper) };
    pen.sheet((13.0, 15.0, 100.0, 68.0), 10.0, ground, ink, 0.0);
    pen.line(&[(14.0, 32.0), (112.0, 32.0)], 2.1, ground.lerp_to_gamma(over, 0.24));
    (0..3).for_each(|nth| pen.disc(24.0 + 7.0 * nth as f32, 24.0, 1.0, over, over));
    match art {
        Art::Page => {
            for (y, end) in [(48.0, 63.0), (57.0, 54.0), (66.0, 39.0)] {
                pen.line(&[(26.0, y), (end, y)], 4.0, theme.edge);
            }
            pen.disc(94.0, 65.0, 29.0, tint, ink);
            // The shoulders are what of a disc is inside the other one.
            let around = |nth: i32| {
                let (x, y) = (nth as f32 / 12.0 * 18.0, 87.0 - 17.0 * (1.0 - (nth as f32 / 12.0).powi(2)).sqrt());
                pen.at(94.0 + x, y)
            };
            let below =
                |nth: i32| pen.at(94.0 + nth as f32 / 12.0 * 18.0, 87.0 + 7.0 * (1.0 - (nth as f32 / 12.0).powi(2)));
            let body = (-12..=12).map(around).chain((-11..=11).rev().map(below)).collect();
            painter.add(Shape::convex_polygon(body, accent, Stroke::new(2.1 * SCALE, ink)));
            pen.disc(94.0, 57.0, 9.0, accent, ink);
        }
        Art::Terminal | Art::Work => {
            pen.line(&[(29.0, 48.0), (38.0, 56.0), (29.0, 64.0)], 4.0, accent);
            pen.line(&[(45.0, 64.0), (58.0, 64.0)], 4.0, accent);
            if art == Art::Terminal {
                pen.disc(94.0, 65.0, 26.0, tint, ink);
                pen.line(&[(81.0, 66.0), (89.0, 74.0), (106.0, 56.0)], 5.0, ink);
            } else {
                pen.sheet((93.0, 57.0, 26.0, 33.0), 3.0, accent, ink, 0.0);
                pen.sheet((74.0, 42.0, 29.0, 48.0), 3.0, paper, ink, 0.0);
                for (x, y) in [(83.0, 53.0), (94.0, 53.0), (83.0, 65.0), (94.0, 65.0), (111.0, 66.0), (111.0, 77.0)] {
                    pen.line(&[(x, y), (x, y + 2.0)], 4.0, ink);
                }
                pen.sheet((84.0, 75.0, 9.0, 15.0), 0.0, accent, ink, 0.0);
                pen.line(&[(68.0, 90.0), (125.0, 90.0)], 2.1, ink);
            }
        }
    }
}
