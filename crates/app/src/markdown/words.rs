//! The words of a line: what is strong in them, what is code and what leads somewhere.

use super::{
    Fences, Reader, Target, Tier, is_inline, links,
    math::{self, Form, Formula, NOT_READ, ROOM},
    options,
};
use crate::{
    sheet::{Setter, Sheet, extent},
    theme::{Face, LEADING_READING, RADIUS_SM, Theme},
};
use egui::{
    Align, Color32, FontId, Galley, Margin, Rect, TextFormat, pos2,
    text::{CCursor, LayoutJob, TextWrapping},
    vec2,
};
use pulldown_cmark::{Event, Parser, Tag, TagEnd, TextMergeStream};
use std::{ops::Range, rc::Rc};

/// Some letters of a text, counted from its first.
type Letters = Range<usize>;

/// Words that are being put together.
struct Line<'a> {
    set: &'a Setter<'a>,
    width: f32,
    size: f32,
    job: LayoutJob,
    letters: usize,
    links: Vec<(Letters, Rc<Target>)>,
    codes: Vec<Letters>,
    /// The formulas, by the letter that keeps their room, and why those that stay in letters do.
    forms: Vec<(usize, Form)>,
    unread: Vec<(Letters, String)>,
    /// The end of a line, written once more of the text comes.
    breaks: Option<TextFormat>,
    /// The name of a file leads to it.
    files: bool,
}

impl<'a> Line<'a> {
    fn of(set: &'a Setter, width: f32, size: f32, files: bool) -> Self {
        let job = LayoutJob { wrap: TextWrapping::wrap_at_width(width), ..LayoutJob::default() };
        let (links, codes, forms, unread) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        Self { set, width, size, job, letters: 0, links, codes, forms, unread, breaks: None, files }
    }

    fn put(&mut self, text: &str, format: TextFormat) -> Letters {
        if let Some(format) = self.breaks.take() {
            self.put("\n", format);
        }
        let from = self.letters;
        self.letters += text.chars().count();
        self.job.append(text, 0.0, format);
        from..self.letters
    }

    /// Words that lead there.
    fn lead(&mut self, text: &str, mut format: TextFormat, target: &Rc<Target>) -> Letters {
        format.underline = Theme::hairline(format.color.gamma_multiply(0.45));
        let letters = self.put(text, format);
        match self.links.last_mut() {
            // One link may be written in several ways.
            Some((before, known)) if before.end == letters.start && Rc::ptr_eq(known, target) => {
                before.end = letters.end
            }
            _ => self.links.push((letters.clone(), target.clone())),
        }
        letters
    }

    /// Words with what they name in them.
    fn say(&mut self, text: &str, format: &TextFormat) {
        let (mut at, files) = (0, self.files);
        for (named, target) in links::among(text).into_iter().filter(|(_, target)| files || !target.is_file()) {
            if at < named.start {
                self.put(&text[at..named.start], format.clone());
            }
            at = named.end;
            let format = TextFormat { color: self.set.theme.accent, ..format.clone() };
            self.lead(&text[named], format, &Rc::new(target));
        }
        if at < text.len() {
            self.put(&text[at..], format.clone());
        }
    }

    fn code(&mut self, text: &str, mut format: TextFormat, target: Option<Rc<Target>>) {
        // The room of its box, which is drawn under it.
        format.background_margin = Margin::symmetric(6, 0);
        // A path in a code keeps the ink of the code, its line says that it leads there.
        if target.is_some() {
            format.color = self.set.theme.accent;
        }
        let own = || links::code(text).filter(|target| self.files || !target.is_file()).map(Rc::new);
        let letters = match target.or_else(own) {
            Some(target) => self.lead(text, format, &target),
            None => self.put(text, format),
        };
        self.codes.push(letters);
    }

    /// A formula among them, in the room of one letter that nobody sees. One that could not be read stays as it was
    /// written, with a line under it.
    fn formula(&mut self, formula: &Formula, mut format: TextFormat) {
        let form = match math::form(self.set, formula, self.size, format.color, self.width) {
            Ok(form) => form,
            Err(why) => {
                format.underline = Theme::hairline(self.set.theme.danger);
                let letters = self.put(&formula.source, format);
                return self.unread.push((letters, self.set.words.fill(NOT_READ, why)));
            }
        };
        let text = FontId::new(self.size, Face::Text.into());
        let space = self.set.ctx.fonts_mut(|fonts| fonts.glyph_width(&text, ROOM)) / self.size;
        let sinks = self.sinks();
        let above = (form.height - sinks).max(form.sheet.size.y - form.height + sinks);
        format.line_height = format.line_height.map(|tall| tall.max(above * 2.0 + 2.0));
        format.font_id = FontId::new(form.sheet.size.x / space.max(0.01), Face::Text.into());
        let letters = self.put(&math::room(&formula.source), format);
        self.forms.push((letters.end - 1, form));
    }

    /// How far the letters stand under the middle of their line.
    fn sinks(&self) -> f32 {
        let letter = self.set.text("x", Theme::text(Face::Text, self.size, Color32::WHITE), f32::INFINITY);
        let glyph = letter.rows.first().and_then(|row| row.glyphs.first());
        glyph.map_or(0.0, |glyph| glyph.font_ascent - glyph.font_height / 2.0)
    }

    /// Lays them out under others, unless there is nothing to say.
    fn over(self, sheet: &mut Sheet) {
        if !self.forms.is_empty() || !self.job.text.trim().is_empty() {
            under(sheet, &self.end());
        }
    }

    /// Lays them out, with the boxes of what is code in them and what opens the links.
    fn end(mut self) -> Sheet {
        let theme = self.set.theme;
        let sinks = if self.forms.is_empty() { 0.0 } else { self.sinks() };
        if !self.forms.is_empty() {
            // The words of a line that a formula makes higher stay in its middle.
            self.job.sections.iter_mut().for_each(|section| section.format.valign = Align::Center);
        }
        let galley = self.set.job(self.job);
        let mut sheet = Sheet::default();
        for rect in self.codes.iter().flat_map(|letters| rects(&galley, letters)) {
            // After its last letter, a line counts the room of the box already.
            let place = Rect::from_x_y_ranges(rect.left() - 6.0..=rect.right(), rect.y_range());
            let place = place.shrink2(vec2(0.0, (rect.height() - self.size * 1.375) / 2.0));
            sheet.fill(place, RADIUS_SM, theme.surface_2, theme.border);
        }
        sheet.text(pos2(0.0, 0.0), galley.clone());
        for (letter, form) in self.forms {
            let room = galley.pos_from_cursor(CCursor { index: letter.into(), prefer_next_row: true });
            sheet.place(&form.sheet, vec2(room.left(), room.center().y + sinks - form.height));
        }
        for (letters, why) in self.unread {
            rects(&galley, &letters).into_iter().for_each(|rect| sheet.told(rect, &*why, true));
        }
        sheet.size = extent(&galley, self.width);
        for (letters, target) in self.links {
            let name: String = galley.text().chars().skip(letters.start).take(letters.len()).collect();
            for rect in rects(&galley, &letters) {
                sheet.link(self.set, rect, name.clone(), target.clone());
            }
        }
        sheet
    }
}

/// Puts one under another, where there is one.
fn under(sheet: &mut Sheet, next: &Sheet) {
    let top = if sheet.size.y > 0.0 { sheet.size.y + 4.0 } else { 0.0 };
    sheet.place(next, vec2(0.0, top));
}

/// A text as it was written, with what it names.
pub fn plain(set: &Setter, text: &str, size: f32, ink: Color32, width: f32) -> Sheet {
    let mut format = Theme::text(Face::Text, size, ink);
    format.line_height = Some(LEADING_READING);
    let mut line = Line::of(set, width, size, true);
    line.say(text, &format);
    line.end()
}

/// The words of a line alone, without what makes them strong or code.
pub fn bare(text: &str) -> String {
    let words = Parser::new_ext(text, options()).filter_map(|event| match event {
        Event::Text(text) | Event::Code(text) => Some(text.into_string()),
        _ => None,
    });
    words.collect()
}

/// One line of words, whatever it begins with: a dash there makes no list.
pub fn inline(set: &Setter, text: &str, width: f32, (face, size, leading): (Face, f32, f32), ink: Color32) -> Sheet {
    // After a dot nothing opens a block, and what is strong or leaning still does.
    let dotted = format!(".{text}");
    let mut events: Vec<_> = TextMergeStream::new(Parser::new_ext(&dotted, options())).collect();
    if let Some(Event::Text(first)) = events.get_mut(1) {
        *first = first[1..].to_string().into();
    }
    let events = events.into_iter().skip(1).peekable();
    let (fences, tier) = (Fences::default(), Tier::Answer);
    let (ticked, follows, files, depth, hugs, fills) = (None, true, true, 0, false, false);
    Reader { set, ink, events, ticked, follows, fences, tier, files, formulas: &[], depth, hugs, fills }
        .words(width, face, size, leading)
}

impl<'a, 'b, I: Iterator<Item = Event<'a>>> Reader<'a, 'b, I> {
    /// Words up to the next block or end, which stays.
    pub(super) fn words(&mut self, width: f32, face: Face, size: f32, leading: f32) -> Sheet {
        let mut line = Line::of(self.set, width, size, self.files);
        // The lines over the last formula that has its own.
        let mut above = Sheet::default();
        let (mut strong, mut leaning, mut struck) = (0, 0, 0);
        let mut ink = self.ink;
        // The link that is being read, and where it leads if anywhere.
        let mut open: Option<Option<Rc<Target>>> = None;
        while let Some(event) = self.events.next_if(is_inline) {
            let format = |code: bool| {
                let face = match (code, strong > 0) {
                    (true, _) => Face::Mono,
                    (false, true) => Face::Bold,
                    (false, false) => face,
                };
                let mut format = Theme::text(face, if code { size * 0.875 } else { size }, ink);
                format.line_height = Some(leading);
                format.italics = leaning > 0;
                if struck > 0 {
                    format.strikethrough = Theme::hairline(ink);
                }
                format
            };
            match event {
                Event::Start(Tag::Strong) => strong += 1,
                Event::End(TagEnd::Strong) => strong -= 1,
                Event::Start(Tag::Emphasis) => leaning += 1,
                Event::End(TagEnd::Emphasis) => leaning -= 1,
                Event::Start(Tag::Strikethrough) => struck += 1,
                Event::End(TagEnd::Strikethrough) => struck -= 1,
                Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
                    let target = links::target(&math::back(&dest_url, self.formulas));
                    open = Some(target.filter(|target| self.files || !target.is_file()).map(Rc::new));
                }
                Event::End(TagEnd::Link | TagEnd::Image) => open = None,
                Event::Code(text) => line.code(&text, format(true), open.clone().flatten()),
                Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => match &open {
                    Some(Some(target)) => {
                        let format = TextFormat { color: self.set.theme.accent, ..format(false) };
                        line.lead(&math::back(&text, self.formulas), format, target);
                    }
                    Some(None) => drop(line.put(&math::back(&text, self.formulas), format(false))),
                    None => self.said(&text, &mut line, &mut above, &format(false)),
                },
                // An agent that ends a line means it: what a program printed is read line by line.
                Event::SoftBreak | Event::HardBreak => line.breaks = (line.letters > 0).then(|| format(false)),
                Event::TaskListMarker(done) => {
                    self.ticked = Some(done);
                    // Of a plan, the step that comes next is what a person looks for.
                    if self.tier == Tier::Plan && done {
                        (struck, ink) = (struck + 1, self.set.theme.subtle);
                    } else if self.tier == Tier::Plan && self.follows {
                        ink = self.set.theme.foreground;
                    }
                }
                _ => {}
            }
        }
        if above.size.y == 0.0 {
            return line.end();
        }
        line.over(&mut above);
        above
    }

    /// Words, and the formulas among them: one that has its own line ends the one before it.
    fn said(&self, text: &str, line: &mut Line<'b>, above: &mut Sheet, format: &TextFormat) {
        for (words, formula) in math::cut(text, self.formulas) {
            let Some(formula) = formula else {
                line.say(&text[words], format);
                continue;
            };
            let (width, size) = (line.width, line.size);
            let shown = formula.display.then(|| math::shown(self.set, formula, size, format.color, width));
            if let Some(Ok(shown)) = shown {
                std::mem::replace(line, Line::of(self.set, width, size, self.files)).over(above);
                under(above, &shown);
            } else {
                line.formula(formula, format.clone());
            }
        }
    }
}

/// Where letters of a text are: a box for each line they are on.
fn rects(galley: &Galley, letters: &Letters) -> Vec<Rect> {
    let mut rects: Vec<Rect> = Vec::new();
    for letter in letters.clone() {
        let from = galley.pos_from_cursor(CCursor { index: letter.into(), prefer_next_row: true });
        let to = galley.pos_from_cursor(CCursor { index: (letter + 1).into(), prefer_next_row: false });
        match rects.last_mut() {
            Some(line) if (line.top() - from.top()).abs() < 1.0 => line.max.x = line.max.x.max(to.right()),
            _ => rects.push(Rect::from_min_max(from.min, pos2(to.right().max(from.left()), from.bottom()))),
        }
    }
    rects
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_goes_to_the_next_line_has_one_box() {
        let ctx = egui::Context::default();
        Theme::install(&ctx);
        let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
            let set = Setter { ctx: ui.ctx(), theme: &Theme::of(ui.ctx()), words: crate::words::Words::of("en") };
            let lay = |width| set.text("see src/map.ts", Theme::text(Face::Text, 16.0, Color32::WHITE), width);
            let laid = lay(lay(f32::INFINITY).size().x - 2.0);
            let boxes = rects(&laid, &(4..14));
            assert_eq!((laid.rows.len(), boxes.len()), (2, 1), "{boxes:?}");
            assert!(boxes[0].left() < 1.0, "{boxes:?}");
        });
        frame.textures_delta.clear();
    }
}
