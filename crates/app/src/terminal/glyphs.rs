//! The lines of a terminal, each one mesh that is kept until the line changes: its grounds, its letters, its rules.

use super::colours;
use crate::theme::{Face, Theme};
use alacritty_terminal::term::cell::Flags;
use egui::{
    Color32, Context, FontId, Galley, Mesh, Pos2, Rect, Vec2,
    epaint::text::{LayoutJob, PlacedRow, Row, UvRect},
    pos2, vec2,
};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};

pub const SIZE: f32 = 13.0;

/// What is in a cell, as it is drawn. Two in the same column lie over each other: a letter and its accent.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Cell {
    pub column: usize,
    pub sign: char,
    pub ink: Color32,
    /// See-through where there is none.
    pub ground: Color32,
    pub flags: Flags,
    /// Of what underlines it.
    pub rule: Color32,
}

impl Cell {
    fn width(&self) -> usize {
        if self.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 }
    }
}

/// Where a letter is in the atlas of glyphs, and in its cell.
#[derive(Clone, Copy)]
struct Letter {
    uv: UvRect,
    at: Pos2,
    wide: f32,
    /// It has colours of its own.
    colored: bool,
}

#[derive(Default)]
pub struct Glyphs {
    pub cell: Vec2,
    pixel: f32,
    /// How much higher than the font a line is, above it.
    above: f32,
    /// How far a letter of the font goes, which a cell cuts.
    wide: f32,
    base: Option<Arc<Galley>>,
    /// By the letter, how heavy it is and whether its ink is light, which a browser draws another way than dark ink.
    letters: HashMap<(char, bool, bool), Option<Letter>>,
    /// Those of the last frame.
    rows: HashMap<u64, Arc<Row>>,
    theme: u64,
    /// How full the atlas was. egui empties it once it is full.
    fill: f32,
}

impl Glyphs {
    /// Measures the font for this screen, and forgets what no longer stands. Says whether it did.
    pub fn ready(&mut self, ctx: &Context, theme: &Theme) -> bool {
        let (pixel, fill) = (1.0 / ctx.pixels_per_point(), ctx.fonts(|fonts| fonts.font_atlas_fill_ratio()));
        let holds = self.base.is_some() && self.pixel == pixel && self.theme == theme.number() && fill >= self.fill;
        self.fill = fill;
        if holds {
            return false;
        }
        let font = FontId::new(SIZE, Face::Terminal.into());
        let base = ctx.fonts_mut(|fonts| fonts.layout_no_wrap("M".into(), font, Color32::WHITE));
        let wide = base.size().x;
        let like = base.rows.first().and_then(|row| row.row.glyphs.first());
        let (ascent, high) = like.map_or((0.0, base.size().y), |letter| (letter.font_ascent, letter.font_height));
        let (cell, above) = cell(wide, [ascent, high - ascent], pixel);
        *self = Self { cell, pixel, wide, above, base: Some(base), theme: theme.number(), fill, ..Self::default() };
        true
    }

    /// All the lines, to be drawn from the top left corner of the screen.
    pub fn screen(&mut self, ctx: &Context, theme: &Theme, lines: &[Vec<Cell>]) -> Option<Arc<Galley>> {
        let base = self.base.clone()?;
        let mut before = std::mem::take(&mut self.rows);
        let mut galley = Galley::clone(&base);
        galley.rows.clear();
        // The letter that it was measured by is not in it. One without a section is not drawn.
        galley.job = Arc::new(LayoutJob { text: String::new(), ..LayoutJob::clone(&base.job) });
        for (nth, line) in lines.iter().enumerate() {
            let mut key = DefaultHasher::new();
            line.hash(&mut key);
            let key = key.finish();
            let known = self.rows.get(&key).cloned().or_else(|| before.remove(&key));
            let row = known.unwrap_or_else(|| self.line(ctx, theme, line, &base.rows[0].row));
            self.rows.insert(key, row.clone());
            galley.rows.push(PlacedRow { pos: pos2(0.0, nth as f32 * self.cell.y), row, ends_with_newline: true });
        }
        let meshes = || galley.rows.iter().map(|row| &row.row.visuals.mesh);
        galley.num_vertices = meshes().map(|mesh| mesh.vertices.len()).sum();
        galley.num_indices = meshes().map(|mesh| mesh.indices.len()).sum();
        let wide = galley.rows.iter().map(|row| row.row.visuals.mesh_bounds.right()).fold(0.0, f32::max);
        galley.rect = Rect::from_min_size(Pos2::ZERO, vec2(wide.max(0.0), lines.len() as f32 * self.cell.y));
        galley.mesh_bounds = galley.rect;
        self.fill = ctx.fonts(|fonts| fonts.font_atlas_fill_ratio());
        Some(Arc::new(galley))
    }

    fn line(&mut self, ctx: &Context, theme: &Theme, cells: &[Cell], like: &Row) -> Arc<Row> {
        let mut mesh = Mesh::default();
        let next = |one: &Cell, two: &Cell| two.ground == one.ground && two.column <= one.column + one.width();
        for run in cells.chunk_by(next).filter(|run| run[0].ground != Color32::TRANSPARENT) {
            let last = &run[run.len() - 1];
            mesh.add_colored_rect(self.place(run[0].column, last.column + last.width()), run[0].ground);
        }
        for cell in cells {
            let place = self.place(cell.column, cell.column + cell.width());
            // What frames and fills is not read.
            let frames = ('\u{2500}'..='\u{259f}').contains(&cell.sign);
            let under = if cell.ground == Color32::TRANSPARENT { colours::ground(theme) } else { cell.ground };
            let ink = if frames { cell.ink } else { colours::readable(cell.ink, under) };
            if let Some((at, uv, colored)) = self.letter(ctx, cell, ink, place) {
                match frames {
                    true => self.reach(&mut mesh, place, at, uv, ink),
                    false => mesh.add_rect_with_uv(at, uv, if colored { Color32::WHITE } else { ink }),
                }
                if cell.flags.contains(Flags::ITALIC) && !frames {
                    // The font has no slanted letters.
                    let first = mesh.vertices.len() - 4;
                    mesh.vertices[first..first + 2].iter_mut().for_each(|corner| corner.pos.x += at.height() * 0.2);
                }
            }
            self.rules(&mut mesh, cell, place);
        }
        let mut row = like.clone();
        row.glyphs.clear();
        row.visuals.mesh_bounds = mesh.calc_bounds();
        row.visuals.glyph_vertex_range = 0..0;
        row.visuals.mesh = mesh;
        Arc::new(row)
    }

    fn place(&self, from: usize, to: usize) -> Rect {
        Rect::from_x_y_ranges(from as f32 * self.cell.x..=to as f32 * self.cell.x, 0.0..=self.cell.y)
    }

    /// Where a letter goes, where it is in the atlas, and whether it has its own colours.
    fn letter(&mut self, ctx: &Context, cell: &Cell, ink: Color32, place: Rect) -> Option<(Rect, Rect, bool)> {
        let bold = cell.flags.contains(Flags::BOLD);
        let light = ink.intensity() >= 0.5;
        let known = self.letters.entry((cell.sign, bold, light));
        let letter = (*known.or_insert_with(|| find(ctx, cell.sign, bold, light)))?;
        // A letter of another font has a width of its own.
        let is_ours = (letter.wide - self.wide).abs() <= 0.5;
        let aside = if is_ours { 0.0 } else { (place.width() - letter.wide) / 2.0 };
        let snap = |value: f32| (value / self.pixel).round() * self.pixel;
        let at = pos2(snap(place.left() + aside + letter.at.x), snap(self.above + letter.at.y));
        let uv = |at: [u16; 2]| pos2(at[0].into(), at[1].into());
        let uv = Rect::from_min_max(uv(letter.uv.min), uv(letter.uv.max));
        Some((Rect::from_min_size(at, letter.uv.size), uv, letter.colored))
    }

    /// Draws what frames or fills, on to the edges of its cell. The letter covers its last pixel in part, or goes over
    /// the edge: that end is cut, and shows what the pixel before it does. No pixel is drawn twice, or it would be darker.
    fn reach(&self, mesh: &mut Mesh, place: Rect, mut at: Rect, mut uv: Rect, ink: Color32) {
        for (axis, far) in [(0, false), (0, true), (1, false), (1, true)] {
            let (edge, end, inward) =
                if far { (place.max[axis], at.max[axis], -1.0) } else { (place.min[axis], at.min[axis], 1.0) };
            let missing = (end - edge) * inward;
            if missing >= 1.5 * self.pixel {
                continue;
            }
            let cut = edge + inward * (missing.max(0.0) + self.pixel);
            let before = inward * ((uv.max[axis] - uv.min[axis]) / 2.0).min(1.5);
            let (mut tip, mut from) = (at, uv);
            (tip.min[axis], tip.max[axis]) = (edge.min(cut), edge.max(cut));
            let seen = if far { uv.max[axis] } else { uv.min[axis] } + before;
            (from.min[axis], from.max[axis]) = (seen, seen);
            mesh.add_rect_with_uv(tip, from, ink);
            let (rest, source) = if far { (&mut at.max, &mut uv.max) } else { (&mut at.min, &mut uv.min) };
            (rest[axis], source[axis]) = (cut, source[axis] + (cut - end) / self.pixel);
        }
        mesh.add_rect_with_uv(at, uv, ink);
    }

    /// What underlines a cell or crosses it.
    fn rules(&self, mesh: &mut Mesh, cell: &Cell, place: Rect) {
        let mut rule = |from: f32, to: f32, y: f32| {
            let at = |x: f32, y: f32| pos2(place.left() + x * place.width(), (y / self.pixel).round() * self.pixel);
            mesh.add_colored_rect(Rect::from_min_max(at(from, y), at(to, y + self.pixel)), cell.rule);
        };
        let (low, flags) = (place.bottom() - 2.0, cell.flags);
        if flags.intersects(Flags::UNDERLINE | Flags::DOUBLE_UNDERLINE) {
            rule(0.0, 1.0, low);
        }
        if flags.contains(Flags::DOUBLE_UNDERLINE) {
            rule(0.0, 1.0, low - 2.0 * self.pixel);
        }
        if flags.intersects(Flags::UNDERCURL | Flags::DOTTED_UNDERLINE | Flags::DASHED_UNDERLINE) {
            rule(0.0, 0.5, low);
        }
        if flags.contains(Flags::UNDERCURL) {
            rule(0.5, 1.0, low - self.pixel);
        }
        if flags.contains(Flags::STRIKEOUT) {
            rule(0.0, 1.0, place.center().y);
        }
    }
}

/// The size of a cell in whole pixels, and how much of it is above a letter that is this wide and goes this far up and
/// down: as xterm has them, which cuts the width, and stands the lines 1.15 times as far apart as the font does.
fn cell(wide: f32, reaches: [f32; 2], pixel: f32) -> (Vec2, f32) {
    // What a division leaves over is not a pixel.
    const LEFT: f32 = 0.01;
    let high: f32 = reaches.into_iter().map(f32::round).sum();
    let high = (high / pixel - LEFT).ceil();
    let cell = vec2((wide / pixel + LEFT).floor().max(1.0), (high * 1.15).floor());
    (cell * pixel, ((cell.y - high) / 2.0).round() * pixel)
}

fn find(ctx: &Context, sign: char, bold: bool, light: bool) -> Option<Letter> {
    let face = if bold { Face::TerminalBold } else { Face::Terminal };
    let ink = if light { Color32::WHITE } else { Color32::BLACK };
    let galley = ctx.fonts_mut(|fonts| fonts.layout_no_wrap(sign.into(), FontId::new(SIZE, face.into()), ink));
    let glyph = galley.rows.first()?.row.glyphs.first()?;
    let (uv, wide) = (glyph.uv_rect, glyph.advance_width);
    (!uv.is_nothing()).then_some(Letter { uv, at: glyph.pos + uv.offset, wide, colored: glyph.is_color })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_is_the_one_of_xterm() {
        // Cascadia Mono at 13: 1200, 1900 and 480 of 2048.
        let of = |pixel| cell(7.617, [12.06, 3.05], pixel);
        assert_eq!(of(1.0), (vec2(7.0, 17.0), 1.0));
        let (large, above) = of(1.0 / 1.5);
        assert_eq!((large * 1.5, above * 1.5), (vec2(11.0, 26.0), 2.0));
    }

    #[test]
    fn a_screen_is_drawn_and_says_nothing_of_the_letter_it_is_measured_by() {
        let ctx = Context::default();
        Theme::install(&ctx);
        let mut drawn = Vec::new();
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let (theme, mut glyphs) = (&Theme::of(ui.ctx()), Glyphs::default());
            glyphs.ready(ui.ctx(), theme);
            let (ink, ground) = (Color32::WHITE, Color32::TRANSPARENT);
            let cell = Cell { column: 0, sign: 'a', ink, ground, flags: Flags::empty(), rule: ink };
            let screen = glyphs.screen(ui.ctx(), theme, &[vec![cell]]).expect("it has no font");
            drawn.push((screen.text().to_owned(), screen.num_vertices));
            ui.painter().galley(Pos2::ZERO, screen, ink);
        });
        assert!(output.shapes.iter().any(|one| matches!(one.shape, egui::Shape::Text(_))), "it is not drawn");
        output.drop_without_applying_deltas();
        assert_eq!(drawn.last(), Some(&(String::new(), 4)));
    }
}
