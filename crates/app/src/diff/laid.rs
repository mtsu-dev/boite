//! The change of a file on the screen, in one column or in two. Where each line stands is known before any is laid out,
//! and only those in view are.

use super::{
    CODE, LEADING, Side, Ways,
    change::{Change, Line, pairs},
    words::{self, Marks},
};
use crate::{
    lit::{self, Ends},
    sheet::{Setter, part},
    texts::Text,
    theme::{Face, TEXT_META, Theme},
    tint,
};
use egui::{
    Align2, Color32, FontId, Galley, Id, Pos2, Rect, Role, Sense, Ui, WidgetInfo, pos2,
    text::{LayoutJob, TextFormat, TextWrapping},
    vec2,
};
use std::{collections::HashMap, sync::Arc};

const HIDDEN: Text = Text("{} unchanged lines", "{} lignes inchangées");
const ONE_HIDDEN: Text = Text("1 unchanged line", "1 ligne inchangée");
/// Signs of a line that show until all of it is asked for: a generated one would fill many screens.
const LONG: usize = 2000;
/// The room of the sign beside a line, and what stays free after its text.
const SIGN: f32 = 14.0;
const END: f32 = 10.0;

pub struct Laid {
    change: Arc<Change>,
    ways: Ways,
    /// The lines that are too long are whole.
    whole: bool,
    width: f32,
    /// The room of the numbers.
    numbers: f32,
    /// The lines of each row, by their place: the second one only beside another.
    rows: Vec<[Option<u32>; 2]>,
    /// How many lines of the screen are above each row, then above what follows the last one.
    tops: Vec<u32>,
    /// Those in view.
    galleys: HashMap<u32, Arc<Galley>>,
    /// The widest line that does not wrap, and how far the text went sideways.
    widest: f32,
    across: f32,
    /// Whether a line is cut.
    pub cut: bool,
}

impl Laid {
    pub fn of(set: &Setter, change: Arc<Change>, ways: Ways, whole: bool, width: f32) -> Self {
        let digits = change.tall().max(100).ilog10() as f32 + 1.0;
        let step = advance(set, '0');
        let numbers = (digits * step + 14.0).max(34.0);
        let lines = if ways.ignore { &change.loose } else { &change.plain };
        let rows = if ways.split { pairs(lines) } else { (0..lines.len()).map(|at| [Some(at as u32), None]).collect() };
        let mut laid = Self {
            ways,
            whole,
            width,
            numbers,
            rows,
            tops: vec![0],
            galleys: HashMap::new(),
            widest: 0.0,
            across: 0.0,
            cut: false,
            change,
        };
        let room = laid.room();
        let mut top = 0;
        for at in 0..laid.rows.len() {
            let mut tall = 1;
            for line in laid.rows[at].into_iter().flatten() {
                let Line::Code { side, old, new } = laid.lines()[line as usize] else { continue };
                let (text, _) = laid.change.read(side, (old, new));
                let cut = (!whole).then(|| cut(text)).flatten();
                let text = &text[..cut.unwrap_or(text.len())];
                // Every sign of a plain text is as wide as the others.
                let all = if text.is_ascii() {
                    (text.len() + 3 * text.bytes().filter(|sign| *sign == b'\t').count()) as f32 * step
                } else {
                    text.chars().map(|sign| if sign == '\t' { 4.0 * step } else { advance(set, sign) }).sum()
                };
                laid.cut |= cut.is_some();
                laid.widest = laid.widest.max(all);
                if ways.wraps() && all > room {
                    tall = tall.max(folds(text, room, 2.0 * step, |sign| match sign {
                        '\t' => 4.0 * step,
                        ' '..='~' => step,
                        _ => advance(set, sign),
                    }));
                }
            }
            top += tall;
            laid.tops.push(top);
        }
        laid
    }

    pub fn tall(&self) -> f32 {
        self.tops.last().copied().unwrap_or_default() as f32 * LEADING
    }

    fn lines(&self) -> &[Line] {
        if self.ways.ignore { &self.change.loose } else { &self.change.plain }
    }

    /// The room of a side, and that of the text in it.
    fn half(&self) -> f32 {
        if self.ways.split { self.width / 2.0 } else { self.width }
    }

    fn room(&self) -> f32 {
        self.half() - self.numbers - SIGN - END
    }

    pub fn draw(&mut self, ui: &Ui, set: &Setter, id: Id, from: Pos2) {
        let (seen, room) = (ui.clip_rect(), self.room());
        let above = |top: &u32| from.y + *top as f32 * LEADING <= seen.top();
        let first = self.tops.partition_point(above).saturating_sub(1);
        self.slide(ui, from);
        let (half, margin) = (self.half(), self.numbers + SIGN);
        let column = |nth: usize| from.x + nth as f32 * half + margin;
        let texts = [0, 1].map(|nth| {
            let place = Rect::from_x_y_ranges(column(nth)..=column(nth) + room + END, seen.y_range());
            part(ui, id.with(nth), place)
        });
        let half_of = |nth: usize| {
            let left = from.x + nth as f32 * half;
            Rect::from_x_y_ranges(left..=left + half, seen.y_range())
        };
        let mut known = std::mem::take(&mut self.galleys);
        for row in first..self.rows.len() {
            let top = from.y + self.tops[row] as f32 * LEADING;
            if top > seen.bottom() {
                break;
            }
            let sides = self.rows[row];
            let columns = if self.ways.split { 2 } else { 1 };
            let mut rows = 1;
            for (nth, line) in sides.into_iter().enumerate().take(columns) {
                let tall = (self.tops[row + 1] - self.tops[row]) as f32 * LEADING;
                let place = Rect::from_min_size(pos2(from.x + nth as f32 * self.half(), top), vec2(self.half(), tall));
                match line.map(|line| (line, self.lines()[line as usize])) {
                    None => drop(ui.painter().rect_filled(place, 0, set.theme.surface_2)),
                    Some((_, Line::Hidden(count))) => {
                        if nth == 0 {
                            let place = Rect::from_min_size(place.min, vec2(self.width, tall));
                            let (told, said) = hidden(ui, set, place, count, self.numbers);
                            // It is read between the lines, which are in there.
                            let told = texts[0].interact(told, id.with(("hidden", row)), Sense::hover());
                            told.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
                        }
                    }
                    Some((line, Line::Code { side, old, new })) => {
                        let (text, mut number) = self.change.read(side, (old, new));
                        // On the left of a pair, one that did not change has the number it had.
                        if side.is_none() && self.ways.split && nth == 0 {
                            number = old + 1;
                        }
                        self.margin(ui, set, place, side, number);
                        let galley = known.remove(&line).or_else(|| self.galleys.get(&line).cloned());
                        let galley = galley.unwrap_or_else(|| self.lay(set, line, text));
                        rows = rows.max(galley.rows.len() as u32);
                        let at = pos2(column(nth) - self.across, top);
                        // Beside each other they are two texts: a hand that goes down one lights nothing of the other.
                        let mut own = lit::here(ui);
                        if self.ways.split {
                            (own.id, own.shown) = (own.id.with(nth), own.shown.intersect(half_of(nth)));
                        }
                        lit::page(ui.ctx(), own, || say(&texts[nth], id.with((line, nth)), at, &galley, side));
                        self.galleys.insert(line, galley);
                    }
                }
            }
            self.settle(ui, row, rows);
        }
        self.read(ui, set, (id, from), first);
    }

    /// Hands over the lines that are out of sight, for a copy that goes over them. Those from `first` on are read up to
    /// the last one in view already.
    pub fn read(&self, ui: &Ui, set: &Setter, (id, from): (Id, Pos2), first: usize) {
        let columns = if self.ways.split { 2 } else { 1 };
        for nth in 0..columns {
            let mut own = lit::here(ui);
            if self.ways.split {
                own.id = own.id.with(nth);
            }
            lit::page(ui.ctx(), own, || {
                if !lit::gathers(ui) {
                    return;
                }
                for (row, sides) in self.rows.iter().enumerate() {
                    let top = from.y + self.tops[row] as f32 * LEADING;
                    let Some(line) = sides[nth].filter(|line| row < first || !self.galleys.contains_key(line)) else {
                        continue;
                    };
                    let Line::Code { side, old, new } = self.lines()[line as usize] else { continue };
                    let galley = self.lay(set, line, self.change.read(side, (old, new)).0);
                    let left = from.x + nth as f32 * self.half() + self.numbers + SIGN - self.across;
                    lit::read(ui, id.with((line, nth)), pos2(left, top), galley, Ends::Line);
                }
            });
        }
    }

    /// The text said how many lines it takes: the rows below follow.
    fn settle(&mut self, ui: &Ui, row: usize, rows: u32) {
        let tall = self.tops[row + 1] - self.tops[row];
        if tall != rows {
            self.tops[row + 1..].iter_mut().for_each(|top| *top = *top + rows - tall);
            ui.ctx().request_repaint();
        }
    }

    /// Follows a wheel that goes sideways, and shows how far the text went.
    fn slide(&mut self, ui: &Ui, from: Pos2) {
        let most = if self.ways.wraps() { 0.0 } else { (self.widest - self.room()).max(0.0) };
        let seen = Rect::from_min_size(from, vec2(self.width, self.tall())).intersect(ui.clip_rect());
        if most > 0.0 && ui.rect_contains_pointer(seen) {
            self.across -= ui.input(|input| input.smooth_scroll_delta().x);
        }
        self.across = self.across.clamp(0.0, most);
        if most > 0.0 {
            let track = seen.with_min_x(seen.left() + self.numbers + SIGN).with_min_y(seen.bottom() - 4.0);
            let share = track.width() / (track.width() + most);
            let left = track.left() + self.across * share;
            let thumb = Rect::from_min_size(pos2(left, track.top()), vec2(track.width() * share, 3.0));
            let ink = Theme::of(ui.ctx()).faint;
            ui.painter().rect_filled(thumb, 2, ink);
        }
    }

    /// The ground of a line, its number and its sign.
    fn margin(&self, ui: &Ui, set: &Setter, place: Rect, side: Option<Side>, number: u32) {
        let theme = set.theme;
        let middle = place.top() + LEADING / 2.0;
        if let Some(side) = side {
            let (sign, wash, ink) = match side {
                Side::Gone => ("-", theme.gone, theme.danger),
                Side::Come => ("+", theme.come, theme.success),
            };
            ui.painter().rect_filled(place, 0, wash);
            let at = pos2(place.left() + self.numbers + SIGN / 2.0, middle);
            ui.painter().text(at, Align2::CENTER_CENTER, sign, FontId::monospace(CODE), ink);
        }
        let at = pos2(place.left() + self.numbers - 8.0, middle);
        let font = FontId::monospace(CODE - 1.0);
        ui.painter().text(at, Align2::RIGHT_CENTER, number, font, theme.muted);
    }

    fn lay(&self, set: &Setter, line: u32, text: &str) -> Arc<Galley> {
        let text = &text[..(!self.whole).then(|| cut(text)).flatten().unwrap_or(text.len())];
        let mut job = LayoutJob::default();
        if let Line::Code { side, old, new } = self.lines()[line as usize] {
            self.change.ink(&mut job, set.theme, (side, old, new), text.len(), &format(set));
            let marks: Vec<_> = self.marks(line).into_iter().filter(|mark| mark.end <= text.len()).collect();
            tint::mark(&mut job, &marks, ground(set.theme, side));
        }
        if self.ways.wraps() {
            job.wrap = TextWrapping::wrap_at_width(self.room());
            let step = advance(set, '0');
            job.sections.iter_mut().take(1).for_each(|section| section.wrap_indent = 2.0 * step);
        }
        set.job(job)
    }

    fn side(&self, line: u32) -> Option<Side> {
        match self.lines().get(line as usize) {
            Some(Line::Code { side, .. }) => *side,
            _ => None,
        }
    }

    /// The words of a line that the one in front of it has not: the first that went stands in front of the first that
    /// came after it, and so on.
    fn marks(&self, line: u32) -> Marks {
        let Some(side) = self.side(line) else { return Marks::new() };
        let run = |from: u32, side| (0..from).rev().take_while(|at| self.side(*at) == Some(side)).count() as u32;
        let ahead = |from: u32, side| (from..).take_while(|at| self.side(*at) == Some(side)).count() as u32;
        let (gone, come) = match side {
            Side::Gone => {
                let (nth, first) = (run(line, side), line + ahead(line, side));
                if nth >= ahead(first, Side::Come) {
                    return Marks::new();
                }
                (line, first + nth)
            }
            Side::Come => {
                let nth = run(line, side);
                let before = run(line - nth, Side::Gone);
                if nth >= before {
                    return Marks::new();
                }
                (line - nth - before + nth, line)
            }
        };
        let text = |line: u32| match self.lines()[line as usize] {
            Line::Code { side, old, new } => self.change.read(side, (old, new)).0,
            Line::Hidden(_) => "",
        };
        let [before, after] = words::changed(text(gone), text(come)).unwrap_or_default();
        if side == Side::Gone { before } else { after }
    }
}

pub fn format(set: &Setter) -> TextFormat {
    TextFormat { line_height: Some(LEADING), ..Theme::text(Face::Mono, CODE, set.theme.foreground) }
}

/// The ground of the words that changed.
pub fn ground(theme: &Theme, side: Option<Side>) -> Color32 {
    if side == Some(Side::Gone) { theme.danger } else { theme.success }.gamma_multiply(0.24)
}

/// How far a sign takes the text.
fn advance(set: &Setter, sign: char) -> f32 {
    let spacing = Theme::text(Face::Mono, CODE, Color32::PLACEHOLDER).extra_letter_spacing;
    set.ctx.fonts_mut(|fonts| fonts.glyph_width(&FontId::monospace(CODE), sign)) + spacing
}

fn cut(text: &str) -> Option<usize> {
    if text.len() <= LONG { None } else { text.char_indices().nth(LONG).map(|(at, _)| at) }
}

/// Words that a person can select.
fn say(ui: &Ui, id: Id, at: Pos2, galley: &Arc<Galley>, side: Option<Side>) {
    let rect = Rect::from_min_size(at, galley.size().max(vec2(4.0, LEADING)));
    let said = ui.interact(rect, id, Sense::hover());
    let sign = side.map_or("", |side| if side == Side::Gone { "- " } else { "+ " });
    said.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{sign}{}", galley.text())));
    let right = ui.max_rect().right();
    lit::lines(ui, id, at, (galley.clone(), Ends::Line), right, Color32::PLACEHOLDER);
}

/// Says where the text is, and what it says.
fn hidden(ui: &Ui, set: &Setter, place: Rect, count: u32, numbers: f32) -> (Rect, String) {
    let said: String = if count == 1 { set.words.say(ONE_HIDDEN).into() } else { set.words.fill(HIDDEN, count) };
    ui.painter().rect_filled(place, 0, set.theme.surface_2);
    let at = pos2(place.left() + numbers + SIGN, place.center().y);
    let face = FontId::proportional(TEXT_META - 1.0);
    (ui.painter().text(at, Align2::LEFT_CENTER, &said, face, set.theme.subtle), said)
}

/// How many lines a text takes in that room, cut where egui cuts it: after the last space, else after a sign, else
/// anywhere.
fn folds(text: &str, room: f32, indent: f32, wide: impl Fn(char) -> f32) -> u32 {
    let mut rows = 1;
    // Where the row starts, where the text is, and where it would end after a space, a dash, a sign or anything.
    let (mut start, mut at) = (0.0, 0.0);
    let mut ends = [None::<f32>; 4];
    for sign in text.chars() {
        let end = at + wide(sign);
        let before = if rows > 1 { indent } else { 0.0 };
        if room < before + end - start
            && let Some(last) = ends.iter().flatten().next().copied()
        {
            rows += 1;
            start = last;
            ends.iter_mut().for_each(|end| *end = end.filter(|end| *end > last));
        }
        let kind = match sign {
            _ if sign.is_whitespace() => 0,
            '-' => 1,
            _ if sign.is_ascii_punctuation() => 2,
            _ => 3,
        };
        ends[kind] = Some(end);
        ends[3] = Some(end);
        at = end;
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::words::Words;

    #[test]
    fn the_lines_are_as_tall_as_was_said() {
        let ctx = egui::Context::default();
        Theme::install(&ctx);
        let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
            let set = Setter { ctx: ui.ctx(), theme: &Theme::of(ui.ctx()), words: Words::of("en") };
            let text = [
                "    let shown = if rows.is_flipped(&whole) { all.len() } else { all.len().min(GLANCE) };",
                "https://example.com/a-long-one/that/has/no/space/at/all?but=signs&and=words_that_are_long",
                &"x".repeat(300),
                "\t\tif (one === two) {\treturn three; } // and so on, for as long as it takes to wrap twice",
                "Une ligne accentuée, où l'été dure « longtemps » et où rien n'est coupé à côté de sa place.",
                "",
            ];
            let change = Arc::new(Change::between(String::new(), text.join("\n")));
            for width in [180.0, 243.0, 377.0, 512.0, 900.0] {
                let laid = Laid::of(&set, change.clone(), Ways::default(), false, width);
                for (line, text) in text.iter().enumerate().take(5) {
                    let real = laid.lay(&set, line as u32, text).rows.len() as u32;
                    assert_eq!(laid.tops[line + 1] - laid.tops[line], real, "{text} in {width}");
                }
            }
        });
        frame.textures_delta.clear();
    }
}
