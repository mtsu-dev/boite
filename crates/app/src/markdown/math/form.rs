//! A formula in the glyphs it is written with.

use super::{Formula, ROOM, room};
use crate::{
    sheet::{Setter, Sheet},
    theme::{FORMULAS, Face},
};
use egui::{Align2, Color32, FontFamily, FontId, Mesh, Pos2, Rect, Shape, Stroke, TextFormat, epaint, pos2, vec2};
use ratex_layout::LayoutOptions;
use ratex_types::{
    color::Color,
    display_item::{DisplayItem, DisplayList},
    math_style::MathStyle,
    path_command::PathCommand,
};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

/// How large its letters are beside those of a text: they are smaller of the same size.
const LARGER: f32 = 1.21;
/// How many are kept while an answer comes, whose last lines are laid out again at each word.
const KEPT: usize = 128;

/// A formula, and how high it stands over its line.
pub struct Form {
    pub sheet: Sheet,
    pub height: f32,
}

type Known = HashMap<(String, bool), Rc<Result<DisplayList, String>>>;

/// Where each of its signs is, or why it could not be read.
fn read(tex: &str, display: bool) -> Rc<Result<DisplayList, String>> {
    thread_local! {
        static KNOWN: RefCell<Known> = RefCell::default();
    }
    let key = (tex.to_string(), display);
    KNOWN.with_borrow_mut(|known| {
        if let Some(read) = known.get(&key) {
            return read.clone();
        }
        if known.len() == KEPT {
            known.clear();
        }
        let laid = || {
            let nodes = ratex_parser::parse(tex).map_err(|error| error.message)?;
            let style = if display { MathStyle::Display } else { MathStyle::Text };
            let laid = ratex_layout::layout(&nodes, &LayoutOptions { style, ..LayoutOptions::default() });
            ratex_layout::validate_layout(&laid)?;
            Ok(ratex_layout::to_display_list(&laid))
        };
        known.entry(key).or_insert(Rc::new(laid())).clone()
    })
}

/// A formula among words of that size, or why it could not be read. One that is wider than the room is smaller.
pub fn form(set: &Setter, formula: &Formula, size: f32, ink: Color32, room: f32) -> Result<Form, String> {
    let read = read(&formula.tex, formula.display);
    let list = (*read).as_ref().map_err(Clone::clone)?;
    let wide = (list.width as f32).max(0.01);
    let em = (size * LARGER).min(room / wide);
    let pen = Pen { set, em, ink, wide };
    let mut sheet = Sheet::default();
    for item in &list.items {
        pen.draw(item, &mut sheet);
    }
    sheet.size = vec2(wide, (list.height + list.depth) as f32) * em;
    sheet.told(Rect::from_min_size(Pos2::ZERO, sheet.size), &*formula.tex, false);
    Ok(Form { sheet, height: list.height as f32 * em })
}

/// A formula on a line of its own, in the middle.
pub fn shown(set: &Setter, formula: &Formula, size: f32, ink: Color32, width: f32) -> Result<Sheet, String> {
    let form = form(set, formula, size, ink, width)?.sheet;
    let mut sheet = Sheet::default();
    let at = pos2((width - form.size.x) / 2.0, 4.0);
    // Letters that nobody sees, for a selection to go through.
    let space = set.ctx.fonts_mut(|fonts| fonts.glyph_width(&FontId::new(size, Face::Text.into()), ROOM)) / size;
    let font = FontId::new(form.size.x / space.max(0.01), Face::Text.into());
    let format = TextFormat { line_height: Some(form.size.y), ..TextFormat::simple(font, Color32::TRANSPARENT) };
    sheet.text(at, set.text(room(&formula.source), format, f32::INFINITY));
    sheet.place(&form, at.to_vec2());
    sheet.size = vec2(width, form.size.y + 8.0);
    Ok(sheet)
}

struct Pen<'a> {
    set: &'a Setter<'a>,
    /// How many points one of its units is.
    em: f32,
    ink: Color32,
    wide: f32,
}

impl Pen<'_> {
    fn at(&self, x: f64, y: f64) -> Pos2 {
        pos2(x as f32, y as f32) * self.em
    }

    /// Black is the ink of the text, which is no black on a dark ground.
    fn ink(&self, color: &Color) -> Color32 {
        if *color == Color::BLACK {
            return self.ink;
        }
        let [red, green, blue, alpha] = [color.r, color.g, color.b, color.a].map(|part| (part * 255.0) as u8);
        Color32::from_rgba_unmultiplied(red, green, blue, alpha)
    }

    fn draw(&self, item: &DisplayItem, sheet: &mut Sheet) {
        match item {
            DisplayItem::GlyphPath { x, y, scale, font, char_code, color } => {
                let Some(sign) = char::from_u32(*char_code) else { return };
                let face = FORMULAS.iter().find(|face| face.strip_prefix("KaTeX_") == Some(font));
                let family = face.map_or_else(|| Face::Text.into(), |face| FontFamily::Name((*face).into()));
                let format = TextFormat::simple(FontId::new(*scale as f32 * self.em, family), self.ink(color));
                let galley = self.set.text(sign, format, f32::INFINITY);
                let line = galley.rows.first().and_then(|row| Some(row.pos.y + row.glyphs.first()?.pos.y));
                sheet.mark(Align2::LEFT_TOP, self.at(*x, *y) - vec2(0.0, line.unwrap_or_default()), galley);
            }
            DisplayItem::Line { x, y, width, thickness, color, dashed } => {
                let tall = (*thickness as f32 * self.em).max(1.0);
                let (from, to) = (self.at(*x, *y), self.at(x + width, *y));
                let color = self.ink(color);
                if *dashed {
                    let dashes = Shape::dashed_line(&[from, to], Stroke::new(tall, color), 4.0, 3.0);
                    dashes.into_iter().for_each(|dash| sheet.shape(dash));
                } else {
                    let rule = Rect::from_min_max(from - vec2(0.0, tall / 2.0), to + vec2(0.0, tall / 2.0));
                    sheet.fill(rule, 0, color, Color32::TRANSPARENT);
                }
            }
            DisplayItem::Rect { x, y, width, height, color } => {
                let rect = Rect::from_min_max(self.at(*x, *y), self.at(x + width, y + height));
                sheet.fill(rect, 0, self.ink(color), Color32::TRANSPARENT);
            }
            DisplayItem::Path { x, y, commands, fill, color } => {
                let color = self.ink(color);
                for line in lines(commands) {
                    // An arrow is as long as the longest there can be, and cut where its formula ends.
                    let points = line.into_iter().map(|at| pos2((at.x + *x as f32).clamp(-1.0, self.wide + 1.0), at.y));
                    let mut points: Vec<_> = points.map(|at| pos2(at.x, at.y + *y as f32) * self.em).collect();
                    points.dedup_by(|one, other| one.distance_sq(*other) < 1e-4);
                    if *fill {
                        sheet.shape(filled(&points, color));
                        // Its edge, which a mesh leaves hard.
                        sheet.shape(Shape::closed_line(points, Stroke::new(0.5, color)));
                    } else {
                        sheet.shape(Shape::line(points, Stroke::new((self.em * 0.04).max(1.0), color)));
                    }
                }
            }
        }
    }
}

/// The lines of a path, their bends cut in short ones.
fn lines(commands: &[PathCommand]) -> Vec<Vec<Pos2>> {
    let at = |x: f64, y: f64| pos2(x as f32, y as f32);
    let mut lines: Vec<Vec<Pos2>> = Vec::new();
    for command in commands {
        if let PathCommand::MoveTo { x, y } = command {
            lines.push(vec![at(*x, *y)]);
            continue;
        }
        let Some(line) = lines.last_mut() else { continue };
        let from = line.last().copied().unwrap_or_default();
        let mut bend = |points: [Pos2; 4]| {
            let bend = epaint::CubicBezierShape::from_points_stroke(points, false, Color32::TRANSPARENT, Stroke::NONE);
            line.extend((1_u8..=8).map(|step| bend.sample(f32::from(step) / 8.0)));
        };
        match command {
            PathCommand::MoveTo { .. } | PathCommand::Close => {}
            PathCommand::LineTo { x, y } => line.push(at(*x, *y)),
            PathCommand::CubicTo { x1, y1, x2, y2, x, y } => bend([from, at(*x1, *y1), at(*x2, *y2), at(*x, *y)]),
            PathCommand::QuadTo { x1, y1, x, y } => {
                let (over, to) = (at(*x1, *y1), at(*x, *y));
                bend([from, from.lerp(over, 2.0 / 3.0), to.lerp(over, 2.0 / 3.0), to]);
            }
        }
    }
    lines
}

/// What a line that may bend inwards goes around.
fn filled(points: &[Pos2], color: Color32) -> Shape {
    let mut mesh = Mesh::default();
    points.iter().for_each(|at| mesh.colored_vertex(*at, color));
    for [one, two, three] in ears(points) {
        mesh.add_triangle(one, two, three);
    }
    Shape::mesh(mesh)
}

/// The triangles it is made of, each cut where nothing else of it is.
fn ears(points: &[Pos2]) -> Vec<[u32; 3]> {
    let side = |a: Pos2, b: Pos2, c: Pos2| (b - a).x * (c - a).y - (b - a).y * (c - a).x;
    let mut left: Vec<u32> = (0..points.len() as u32).collect();
    let of = |index: u32| points[index as usize];
    let ends = points.iter().zip(points.iter().cycle().skip(1));
    let turns = ends.map(|(one, next)| one.x * next.y - one.y * next.x).sum::<f32>().signum();
    let (mut ears, mut at, mut passed) = (Vec::new(), 0, 0);
    while left.len() >= 3 && passed < left.len() {
        at %= left.len();
        let ear = [left[(at + left.len() - 1) % left.len()], left[at], left[(at + 1) % left.len()]];
        let [a, b, c] = ear.map(of);
        let bend = side(a, b, c) * turns;
        let within = |other: &&u32| {
            let point = of(**other);
            !ear.contains(other)
                && [(a, b), (b, c), (c, a)].iter().all(|(from, to)| side(*from, *to, point) * turns > 0.0)
        };
        if bend < 0.0 || bend > 0.0 && left.iter().any(|other| within(&other)) {
            (at, passed) = (at + 1, passed + 1);
            continue;
        }
        if bend > 0.0 {
            ears.push(ear);
        }
        left.remove(at);
        passed = 0;
    }
    ears
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_line_goes_around_is_filled_once() {
        let points = [(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (2.0, 1.0), (0.0, 4.0)].map(|(x, y)| pos2(x, y));
        let area = |points: &[Pos2]| -> f32 {
            let of = |index: u32| points[index as usize];
            let areas = ears(points).into_iter().map(|ear| {
                let [a, b, c] = ear.map(of);
                ((b - a).x * (c - a).y - (b - a).y * (c - a).x).abs() / 2.0
            });
            areas.sum()
        };
        assert_eq!(area(&points), 10.0);
        let mut turned = points;
        turned.reverse();
        assert_eq!(area(&turned), 10.0);
        assert!(ears(&points[..2]).is_empty());
    }

    #[test]
    fn a_formula_is_read_or_says_why() {
        let wide = |tex: &str, display| (*read(tex, display)).as_ref().map(|list| list.width).map_err(Clone::clone);
        assert!(wide(r"\sum_{i=1}^n \frac{a_i}{2}", true).unwrap() > 1.0);
        for whole in [
            r"\sqrt[3]{x^2+y^2} \le \left(\frac{a}{b}\right)",
            r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}",
            r"\begin{cases} x & \text{if } y \\ z \end{cases}",
            r"\begin{aligned} a &= b \\ &= c \end{aligned}",
            r"\overbrace{a+b}^{n} \xrightarrow{f} \mathbb{R} \in \mathcal{L}, \hat{x} \cdot \vec{v}",
            r"\int_0^\infty e^{-x^2}\,dx = \frac{\sqrt{\pi}}{2}",
            r"\text{énergie}",
        ] {
            assert!(wide(whole, false).is_ok(), "{whole}: {:?}", wide(whole, false));
        }
        for broken in [r"\frac{a}{", r"\nothing", r"a^", "}", r"\begin{pmatrix} a", r"\left( a"] {
            assert!(!wide(broken, true).unwrap_err().is_empty(), "{broken}");
        }
    }

    /// An agent writes what it wants: whatever half of a formula comes, the window goes on.
    #[test]
    fn no_text_stops_the_window() {
        let whole = r"\begin{pmatrix}\frac{a}{\sqrt[3]{b}}&\left(\hat{x}^2_1\right)\\\xrightarrow{é}&\text{ça $x$}\end{pmatrix}\def\a{\a\a}\a";
        let cuts: Vec<_> = whole.char_indices().map(|(at, _)| at).collect();
        for from in cuts.iter().step_by(3) {
            for to in cuts.iter().filter(|to| *to >= from) {
                drop(read(&whole[*from..*to], to % 2 == 0));
            }
        }
        drop(read(&"{".repeat(100_000), true));
        drop(read(&r"\sqrt{".repeat(5_000), true));
        drop(read(&"x^".repeat(5_000), true));
        drop(read(r"\rule{100000em}{100000em}", true));
    }
}
