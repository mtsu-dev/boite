//! The forms of a diagram and the words in them.

use super::{
    Scale,
    nodes::{Form, Head, Ink},
};
use crate::{
    sheet::{Setter, Sheet},
    theme::{Face, TEXT_META, Theme},
};
use egui::{Align2, Color32, CornerRadius, Galley, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};
use std::sync::Arc;

/// Words around a middle, a galley for each of their lines.
pub struct Words {
    lines: Vec<Arc<Galley>>,
    pub size: Vec2,
}

impl Words {
    pub fn of(set: &Setter, text: &str, (face, ink): (Face, Color32), scale: Scale, most: f32) -> Self {
        let format = Theme::text(face, TEXT_META * scale.0, ink);
        let whole = set.text(text, format.clone(), most * scale.0);
        let rows = whole.rows.iter().map(|row| row.text());
        let lines: Vec<_> = rows.map(|row| set.text(row.trim_end(), format.clone(), f32::INFINITY)).collect();
        let size = vec2(lines.iter().map(|line| line.size().x).fold(0.0, f32::max), whole.size().y);
        Self { lines, size: if text.is_empty() { Vec2::ZERO } else { size } }
    }

    pub fn put(&self, sheet: &mut Sheet, middle: Pos2) {
        let high = self.size.y / self.lines.len().max(1) as f32;
        let top = middle.y - self.size.y / 2.0;
        for (nth, line) in self.lines.iter().enumerate() {
            let at = pos2(middle.x - line.size().x / 2.0, top + nth as f32 * high);
            if !line.is_empty() {
                sheet.text(at, line.clone());
            }
        }
    }

    /// Over a line: on the ground of the diagram.
    pub fn over(&self, set: &Setter, sheet: &mut Sheet, middle: Pos2) {
        let ground = Rect::from_center_size(middle, self.size + vec2(6.0, 0.0));
        sheet.fill(ground, 2, set.theme.code, Color32::TRANSPARENT);
        self.put(sheet, middle);
    }
}

/// How large a form is around words of this size.
pub fn room(form: Form, words: Vec2, Scale(scale): Scale) -> Vec2 {
    let (wide, high) = (words.x + 28.0 * scale, words.y + 22.0 * scale);
    match form {
        Form::Bare => words + Vec2::splat(4.0 * scale),
        Form::Circle | Form::Ring => {
            let ring = if form == Form::Ring { 10.0 } else { 0.0 };
            Vec2::splat(words.length().max(24.0 * scale) + (10.0 + ring) * scale)
        }
        // Its words fit where it is wide enough for them.
        Form::Diamond => vec2((words.x * 1.6 + 12.0 * scale).max(48.0 * scale), words.y * 2.7 + 4.0 * scale),
        Form::Hexagon | Form::Stadium | Form::Routine => vec2(wide + 10.0 * scale, high),
        Form::Lean(_) | Form::Trapeze(_) => vec2(wide + high, high),
        Form::Flag => vec2(wide + 12.0 * scale, high),
        Form::Drum => vec2(wide, high + 14.0 * scale),
        Form::Box | Form::Round => vec2(wide, high),
    }
}

/// How far inside its room the edge of a form is, so far from the middle of a side. `beside` is the left or the right one.
pub fn inset(form: Form, size: Vec2, beside: bool, from: f32) -> f32 {
    let (along, across) = if beside { (size.x, size.y / 2.0) } else { (size.y, size.x / 2.0) };
    let round = |radius: f32| radius - (radius * radius - from * from).max(0.0).sqrt();
    match form {
        Form::Circle | Form::Ring => round(across),
        Form::Diamond => along / 2.0 * from.abs() / across,
        Form::Stadium if beside => round(across),
        Form::Hexagon if beside => size.y / 4.0 * from.abs() / across,
        Form::Lean(_) | Form::Trapeze(_) if beside => size.y / 4.0,
        Form::Flag if beside => size.y / 4.0 * (1.0 - from.abs() / across),
        _ => 0.0,
    }
}

/// Draws a form in its room.
pub fn outline(sheet: &mut Sheet, theme: &Theme, form: Form, rect: Rect) {
    let (fill, line) = (theme.surface_3, Theme::hairline(theme.edge));
    let corners = |sheet: &mut Sheet, corners: u8| sheet.fill(rect, CornerRadius::same(corners), fill, theme.edge);
    let half = (rect.height() / 2.0).min(120.0) as u8;
    let lean = rect.height() / 2.0;
    let polygon = |points: &[(f32, f32)]| {
        let at = |(x, y): &(f32, f32)| rect.min + vec2(if *x < 0.0 { rect.width() + x } else { *x }, y * rect.height());
        Shape::convex_polygon(points.iter().map(at).collect(), fill, line)
    };
    let end = rect.width();
    match form {
        Form::Bare => {}
        Form::Box => corners(sheet, 4),
        Form::Round => corners(sheet, 10),
        Form::Stadium => corners(sheet, half),
        Form::Circle => corners(sheet, half),
        Form::Ring => {
            corners(sheet, half);
            let inner = rect.shrink(4.0);
            sheet.fill(inner, half.saturating_sub(4), fill, theme.edge);
        }
        Form::Routine => {
            corners(sheet, 2);
            for x in [rect.left() + 7.0, rect.right() - 7.0] {
                sheet.shape(Shape::line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], line));
            }
        }
        Form::Drum => {
            let bend = 7.0_f32.min(rect.height() / 5.0);
            let arc = |y: f32, from: f32| {
                let turn = |step: i32| from + step as f32 / 16.0 * std::f32::consts::PI;
                let at =
                    move |step| pos2(rect.center().x, y) + vec2(turn(step).cos() * end / 2.0, turn(step).sin() * bend);
                (0..=16).map(at).collect::<Vec<_>>()
            };
            let (top, bottom) = (rect.top() + bend, rect.bottom() - bend);
            let mut around = arc(top, std::f32::consts::PI);
            around.extend(arc(bottom, 0.0));
            sheet.shape(Shape::convex_polygon(around, fill, line));
            sheet.shape(Shape::line(arc(top, 0.0), line));
        }
        Form::Diamond => sheet.shape(polygon(&[(end / 2.0, 0.0), (end, 0.5), (end / 2.0, 1.0), (0.0, 0.5)])),
        Form::Hexagon => {
            let side = lean / 2.0;
            sheet.shape(polygon(&[
                (side, 0.0),
                (end - side, 0.0),
                (end, 0.5),
                (end - side, 1.0),
                (side, 1.0),
                (0.0, 0.5),
            ]));
        }
        Form::Lean(true) => sheet.shape(polygon(&[(lean, 0.0), (end, 0.0), (end - lean, 1.0), (0.0, 1.0)])),
        Form::Lean(false) => sheet.shape(polygon(&[(0.0, 0.0), (end - lean, 0.0), (end, 1.0), (lean, 1.0)])),
        Form::Trapeze(true) => sheet.shape(polygon(&[(lean, 0.0), (end - lean, 0.0), (end, 1.0), (0.0, 1.0)])),
        Form::Trapeze(false) => sheet.shape(polygon(&[(0.0, 0.0), (end, 0.0), (end - lean, 1.0), (lean, 1.0)])),
        Form::Flag => {
            // Its notch makes it no convex form: a half over and one under.
            let notch = rect.left_center() + vec2(lean / 2.0, 0.0);
            let halves = [[rect.left_top(), rect.right_top()], [rect.left_bottom(), rect.right_bottom()]];
            for [left, right] in halves {
                let points = vec![left, right, pos2(rect.right(), notch.y), notch];
                sheet.shape(Shape::convex_polygon(points, fill, Stroke::NONE));
            }
            let around = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom(), notch];
            sheet.shape(Shape::closed_line(around.to_vec(), line));
        }
    }
}

/// A line through these points, with what is at its ends.
pub fn line(sheet: &mut Sheet, theme: &Theme, points: Vec<Pos2>, ink: Ink, heads: (Head, Head), scale: Scale) {
    if ink == Ink::Hidden || points.len() < 2 {
        return;
    }
    let stroke = Stroke::new(if ink == Ink::Thick { 2.5 } else { 1.25 }, theme.subtle);
    let last = points.len() - 1;
    for (head, tip, before) in [(heads.0, points[0], points[1]), (heads.1, points[last], points[last - 1])] {
        point(sheet, head, tip, (tip - before).normalized(), Stroke::new(1.25, stroke.color), scale);
    }
    if ink == Ink::Dotted {
        dashed(sheet, &points, stroke);
    } else {
        sheet.shape(Shape::line(points, stroke));
    }
}

/// A dotted line. A long one has longer dots: each of them is a shape of its own.
pub fn dashed(sheet: &mut Sheet, points: &[Pos2], stroke: Stroke) {
    const MOST: f32 = 120.0;
    let long: f32 = points.windows(2).map(|pair| pair[0].distance(pair[1])).sum();
    let dot = (long / 2.0 / MOST).max(4.0);
    Shape::dashed_line(points, stroke, dot, dot).into_iter().for_each(|dash| sheet.shape(dash));
}

fn point(sheet: &mut Sheet, head: Head, tip: Pos2, to: Vec2, line: Stroke, Scale(scale): Scale) {
    let size = 8.0 * scale.max(0.7);
    let beside = to.rot90() * size * 0.45;
    match head {
        Head::None => {}
        Head::Arrow => {
            let back = tip - to * size;
            sheet.shape(Shape::convex_polygon(vec![tip, back + beside, back - beside], line.color, Stroke::NONE));
        }
        Head::Circle => sheet.shape(Shape::circle_filled(tip - to * size * 0.4, size * 0.4, line.color)),
        Head::Cross => {
            let middle = tip - to * size * 0.6;
            for side in [beside, -beside] {
                let arm = to * size * 0.45 + side;
                sheet.shape(Shape::line_segment([middle - arm, middle + arm], line));
            }
        }
    }
}

/// Words of a line that end or begin at a place.
pub fn mark(set: &Setter, sheet: &mut Sheet, anchor: Align2, at: Pos2, text: &str, ink: Color32, scale: Scale) {
    let galley = set.text(text, Theme::text(Face::Text, TEXT_META * scale.0, ink), f32::INFINITY);
    let rect = anchor.anchor_size(at, galley.size());
    sheet.text(rect.min, galley);
}
