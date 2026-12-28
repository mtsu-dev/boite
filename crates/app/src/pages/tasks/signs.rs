//! The signs before what an agent uses, of which the font of the icons lacks a few.

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2};

/// What is before the name of a number.
#[derive(Clone, Copy)]
pub enum Sign {
    Icon(char),
    Card,
    Memory,
    Network,
}

/// How large the square is that they are drawn in, and how thick their lines are there.
const BOX: f32 = 24.0;
const LINE: f32 = 1.75;

/// One of those that the font lacks, in a square of this size.
pub fn draw(painter: &Painter, sign: Sign, middle: Pos2, size: f32, ink: Color32) {
    let part = size / BOX;
    let at = |x: f32, y: f32| middle + vec2(x - BOX / 2.0, y - BOX / 2.0) * part;
    let line = Stroke::new(LINE * part, ink);
    let lines = |all: &[&[(f32, f32)]]| {
        for points in all {
            painter.add(Shape::line(points.iter().map(|(x, y)| at(*x, *y)).collect(), line));
        }
    };
    let frame = |(x, y): (f32, f32), wide: f32, tall: f32, round: f32| {
        let place = Rect::from_min_max(at(x, y), at(x + wide, y + tall));
        painter.rect_stroke(place, round * part, line, StrokeKind::Middle);
    };
    match sign {
        Sign::Icon(_) => {}
        Sign::Card => {
            lines(&[
                &[(2.0, 5.0), (21.0, 5.0), (22.0, 6.0), (22.0, 16.0), (21.0, 17.0), (2.0, 17.0)],
                &[(2.0, 3.0), (2.0, 21.0)],
                &[(7.0, 17.0), (7.0, 20.5), (7.5, 21.0), (13.5, 21.0), (14.0, 20.5), (14.0, 17.0)],
            ]);
            for x in [8.0, 16.0] {
                painter.circle_stroke(at(x, 11.0), 2.0 * part, line);
            }
        }
        Sign::Memory => {
            frame((2.0, 6.0), 20.0, 10.0, 2.0);
            for x in [8.0, 12.0, 16.0] {
                lines(&[&[(x, 10.0), (x, 12.0)], &[(x, 16.0), (x, 18.0)]]);
            }
            lines(&[&[(4.0, 16.0), (4.0, 18.0)], &[(20.0, 16.0), (20.0, 18.0)]]);
        }
        Sign::Network => {
            frame((16.0, 16.0), 6.0, 6.0, 1.0);
            frame((2.0, 16.0), 6.0, 6.0, 1.0);
            frame((9.0, 2.0), 6.0, 6.0, 1.0);
            lines(&[&[(5.0, 16.0), (5.0, 12.0), (19.0, 12.0), (19.0, 16.0)], &[(12.0, 12.0), (12.0, 8.0)]]);
        }
    }
}

/// A round mark that says whether what is beside it moves.
pub fn dot(painter: &Painter, left: f32, middle: f32, ink: Color32) {
    painter.circle_filled(pos2(left + 3.0, middle), 3.0, ink);
}
