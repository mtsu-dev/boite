//! Markdown, laid out. A text is cut into its outer blocks, and one that did not change keeps its sheet: an answer that
//! streams lays out only its end.

use crate::{
    app::Order,
    sheet::{Act, Look, Setter, Sheet, extent},
    texts::COPY,
    theme::{Face, LEADING_READING, RADIUS_MD, RADIUS_SM, TEXT_META, TEXT_READING, Theme, icon},
};
use egui::{
    Align2, Color32, Galley, Margin, Pos2, Rect, Vec2, pos2,
    text::{CCursor, LayoutJob, TextWrapping},
    vec2,
};
use pulldown_cmark::{Alignment, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::{iter::Peekable, ops::Range, rc::Rc, sync::Arc};

const GAP: f32 = 12.0;
const ITEM_GAP: f32 = 4.0;
const INDENT: f32 = 24.0;

/// A block and the text it was laid out from.
pub struct Block {
    source: String,
    ink: Color32,
    sheet: Rc<Sheet>,
}

fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
}

/// Lays a text out, with the blocks known from the last time.
pub fn prose(set: &Setter, text: &str, width: f32, ink: Color32, known: &mut Vec<Block>) -> Sheet {
    let blocks = outer(text);
    known.truncate(blocks.len());
    let mut sheet = Sheet::default();
    let mut before = None;
    for (number, (range, heading)) in blocks.into_iter().enumerate() {
        let source = &text[range];
        if known.get(number).is_none_or(|block| block.source != source || block.ink != ink) {
            let events = Parser::new_ext(source, options()).peekable();
            let block = Block {
                source: source.into(),
                ink,
                sheet: Rc::new(Reader { set, ink, events, ticked: None }.blocks(width, 0)),
            };
            known.truncate(number);
            known.push(block);
        }
        let gap = match before {
            None => 0.0,
            Some(true) => 8.0,
            Some(false) if heading => 22.0,
            Some(false) => GAP,
        };
        let top = sheet.size.y + gap;
        sheet.place(&known[number].sheet, vec2(0.0, top));
        before = Some(heading);
    }
    sheet
}

/// Where the outer blocks of a text are, and which are headings.
fn outer(text: &str) -> Vec<(Range<usize>, bool)> {
    let (mut depth, mut blocks) = (0, Vec::new());
    for (event, range) in Parser::new_ext(text, options()).into_offset_iter() {
        if depth == 0 {
            blocks.push((range, matches!(event, Event::Start(Tag::Heading { .. }))));
        }
        match event {
            Event::Start(_) => depth += 1,
            Event::End(_) => {
                depth -= 1;
                if depth == 0 {
                    // Pushed when it started.
                    continue;
                }
            }
            _ => {}
        }
    }
    blocks
}

/// Some letters of a text, counted from its first.
type Letters = Range<usize>;

struct Reader<'a, 'b, I: Iterator<Item = Event<'a>>> {
    set: &'b Setter<'b>,
    ink: Color32,
    events: Peekable<I>,
    /// The box that the item being read begins with, and whether it is ticked.
    ticked: Option<bool>,
}

impl<'a, I: Iterator<Item = Event<'a>>> Reader<'a, '_, I> {
    /// The blocks up to the end of what holds them, that end included.
    fn blocks(&mut self, width: f32, lists: usize) -> Sheet {
        let mut sheet = Sheet::default();
        while let Some(event) = self.events.peek() {
            let block = match event {
                Event::End(_) => {
                    self.events.next();
                    break;
                }
                Event::Start(tag) if outside(tag) => {
                    let tag = tag.clone();
                    self.events.next();
                    self.block(tag, width, lists)
                }
                Event::Rule => {
                    self.events.next();
                    let mut rule = Sheet::default();
                    let line = Rect::from_min_size(pos2(0.0, 4.0), vec2(width, 1.0));
                    rule.fill(line, 0, self.set.theme.border, Color32::TRANSPARENT);
                    rule
                }
                // A list without blank lines holds its words bare.
                _ => self.words(width, Face::Text, TEXT_READING, LEADING_READING),
            };
            let gap = if sheet.size.y == 0.0 {
                0.0
            } else if lists > 0 {
                ITEM_GAP
            } else {
                GAP
            };
            let top = sheet.size.y + gap;
            sheet.place(&block, vec2(0.0, top));
        }
        sheet
    }

    fn block(&mut self, tag: Tag<'a>, width: f32, lists: usize) -> Sheet {
        match tag {
            Tag::Heading { level, .. } => {
                let size = match level {
                    HeadingLevel::H1 => 22.4,
                    HeadingLevel::H2 => 18.4,
                    _ => TEXT_READING,
                };
                let sheet = self.words(width, Face::Title, size, size * 1.35);
                self.events.next();
                sheet
            }
            Tag::List(first) => self.list(first, width, lists),
            Tag::BlockQuote(_) => self.quote(width),
            Tag::CodeBlock(_) => self.code(width),
            Tag::Table(sides) => self.table(&sides, width),
            // Paragraphs, and what this window gives no form of its own.
            _ => {
                let sheet = self.words(width, Face::Text, TEXT_READING, LEADING_READING);
                self.events.next();
                sheet
            }
        }
    }

    /// Words up to the next block or end, which stays.
    fn words(&mut self, width: f32, face: Face, size: f32, leading: f32) -> Sheet {
        let theme = self.set.theme;
        let mut job = LayoutJob { wrap: TextWrapping::wrap_at_width(width), ..LayoutJob::default() };
        let (mut strong, mut leaning, mut struck) = (0, 0, 0);
        let (mut links, mut codes) = (Vec::<(Letters, String)>::new(), Vec::<Letters>::new());
        let mut open: Option<(usize, String)> = None;
        let mut letters = 0;
        while let Some(event) = self.events.next_if(inline) {
            let mut code = false;
            let text = match &event {
                Event::Start(Tag::Strong) => {
                    strong += 1;
                    continue;
                }
                Event::End(TagEnd::Strong) => {
                    strong -= 1;
                    continue;
                }
                Event::Start(Tag::Emphasis) => {
                    leaning += 1;
                    continue;
                }
                Event::End(TagEnd::Emphasis) => {
                    leaning -= 1;
                    continue;
                }
                Event::Start(Tag::Strikethrough) => {
                    struck += 1;
                    continue;
                }
                Event::End(TagEnd::Strikethrough) => {
                    struck -= 1;
                    continue;
                }
                Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
                    open = Some((letters, dest_url.to_string()));
                    continue;
                }
                Event::End(TagEnd::Link | TagEnd::Image) => {
                    links.extend(open.take().map(|(from, url)| (from..letters, url)));
                    continue;
                }
                Event::Code(text) => {
                    code = true;
                    text.as_ref()
                }
                Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => text.as_ref(),
                // An agent that ends a line means it: what a program printed is read line by line.
                Event::SoftBreak | Event::HardBreak => "\n",
                Event::TaskListMarker(done) => {
                    self.ticked = Some(*done);
                    continue;
                }
                _ => continue,
            };
            let ink = if open.is_some() { theme.accent } else { self.ink };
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
            if open.is_some() {
                format.underline = Theme::hairline(ink);
            }
            let from = letters;
            letters += text.chars().count();
            if code {
                // The room of its box, which is drawn under it.
                format.background_margin = Margin::symmetric(6, 0);
                codes.push(from..letters);
            }
            job.append(text, 0.0, format);
        }
        self.written(&self.set.job(job), &codes, links, (width, size))
    }

    /// Words that are laid out, with the boxes of what is code in them and what opens the links.
    fn written(
        &self,
        galley: &Arc<Galley>,
        codes: &[Letters],
        links: Vec<(Letters, String)>,
        (width, size): (f32, f32),
    ) -> Sheet {
        let theme = self.set.theme;
        let mut sheet = Sheet::default();
        for rect in codes.iter().flat_map(|letters| rects(galley, letters)) {
            // After its last letter, a line counts the room of the box already.
            let place = Rect::from_x_y_ranges(rect.left() - 6.0..=rect.right(), rect.y_range());
            sheet.fill(
                place.shrink2(vec2(0.0, (rect.height() - size * 1.375) / 2.0)),
                RADIUS_SM,
                theme.surface_2,
                theme.border,
            );
        }
        sheet.text(pos2(0.0, 0.0), galley.clone());
        sheet.size = extent(galley, width);
        for (letters, url) in links {
            let name: String = galley.text().chars().skip(letters.start).take(letters.len()).collect();
            for rect in rects(galley, &letters) {
                sheet.press(rect, name.clone(), Look::Link, Order::Visit(url.clone()));
            }
        }
        sheet
    }

    fn list(&mut self, first: Option<u64>, width: f32, lists: usize) -> Sheet {
        let mut sheet = Sheet::default();
        let mut number = first;
        while self.events.next_if(|event| matches!(event, Event::Start(Tag::Item))).is_some() {
            let item = self.blocks(width - INDENT, lists + 1);
            let top = if sheet.size.y == 0.0 { 0.0 } else { sheet.size.y + ITEM_GAP };
            let middle = top + LEADING_READING / 2.0;
            if let Some(done) = self.ticked.take() {
                self.tick(&mut sheet, pos2(INDENT - 14.0, middle), done);
            } else if let Some(number) = &mut number {
                let format = Theme::text(Face::Text, TEXT_READING, self.ink);
                let mark = self.set.text(format!("{number}."), format, f32::INFINITY);
                sheet.mark(Align2::RIGHT_CENTER, pos2(INDENT - 4.5, middle), mark);
                *number += 1;
            } else {
                let dot = Rect::from_center_size(pos2(INDENT - 14.0, middle), Vec2::splat(5.0));
                let fill = if lists == 0 { self.ink } else { Color32::TRANSPARENT };
                sheet.fill(dot, 3, fill, self.ink);
            }
            sheet.place(&item, vec2(INDENT, top));
        }
        self.events.next();
        sheet
    }

    fn tick(&self, sheet: &mut Sheet, at: Pos2, done: bool) {
        let theme = self.set.theme;
        let (fill, edge) = if done { (theme.accent, theme.accent) } else { (Color32::TRANSPARENT, theme.edge) };
        sheet.fill(Rect::from_center_size(at, Vec2::splat(14.0)), 4, fill, edge);
        if done {
            sheet.mark(Align2::CENTER_CENTER, at, self.set.icon(icon::CHECK, 11.0, theme.accent_ink));
        }
    }

    fn quote(&mut self, width: f32) -> Sheet {
        let ink = std::mem::replace(&mut self.ink, self.set.theme.muted);
        let said = self.blocks(width - 24.0, 0);
        self.ink = ink;
        let mut sheet = Sheet::default();
        let ground = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, said.size.y + 16.0));
        sheet.fill(ground, RADIUS_MD, self.set.theme.surface_2, Color32::TRANSPARENT);
        sheet.place(&said, vec2(12.0, 8.0));
        sheet
    }

    fn code(&mut self, width: f32) -> Sheet {
        let mut code = String::new();
        while let Some(Event::Text(text)) = self.events.next() {
            code.push_str(&text);
        }
        code.truncate(code.trim_end_matches('\n').len());
        let set = self.set;
        let mut format = Theme::text(Face::Mono, TEXT_META, set.theme.foreground);
        format.line_height = Some(TEXT_META * 1.6);
        let galley = set.text(code.clone(), format, width - 30.0);
        let mut sheet = Sheet::default();
        let ground = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, galley.size().y + 26.0));
        sheet.fill(ground, RADIUS_MD, set.theme.surface_2, set.theme.border);
        sheet.text(pos2(15.0, 13.0), galley);
        let mut copy = Sheet::default();
        copy.tool(set, pos2(width - 22.0, 20.0), icon::COPY, set.words.say(COPY), Act::Does(Order::Copy(code)));
        sheet.aside(ground, copy);
        sheet
    }

    fn table(&mut self, sides: &[Alignment], width: f32) -> Sheet {
        const LINE: f32 = 20.25;
        let theme = self.set.theme;
        let mut rows: Vec<Vec<Sheet>> = Vec::new();
        // A cell takes an even share of the width at most when all of them together do not fit.
        let most = (width / sides.len().max(1) as f32 - 20.0).max(60.0);
        while let Some(event) = self.events.next() {
            match event {
                Event::Start(Tag::TableHead | Tag::TableRow) => rows.push(Vec::new()),
                Event::Start(Tag::TableCell) => {
                    let face = if rows.len() == 1 { Face::Title } else { Face::Text };
                    let cell = self.words(most, face, TEXT_META, LINE);
                    rows.last_mut().into_iter().for_each(|row| row.push(cell.clone()));
                }
                Event::End(TagEnd::Table) => break,
                _ => {}
            }
        }
        let before = |column: usize| if column == 0 { 0.0 } else { 10.0 };
        let mut widths = vec![0.0_f32; sides.len()];
        for row in &rows {
            for (column, cell) in row.iter().enumerate().take(sides.len()) {
                widths[column] = widths[column].max(cell.size.x + before(column) + 10.0);
            }
        }
        let (mut sheet, mut top, last) = (Sheet::default(), 0.0, rows.len().saturating_sub(1));
        for (number, row) in rows.iter().enumerate() {
            let height = row.iter().map(|cell| cell.size.y).fold(LINE, f32::max) + 12.0;
            let mut left = 0.0;
            for (column, cell) in row.iter().enumerate().take(sides.len()) {
                let room = widths[column] - cell.size.x - 10.0;
                let by = match sides[column] {
                    Alignment::Right => room,
                    Alignment::Center => before(column) + (room - before(column)) / 2.0,
                    Alignment::Left | Alignment::None => before(column),
                };
                sheet.place(cell, vec2(left + by, top + 6.0));
                left += widths[column];
            }
            top += height;
            if number < last {
                let line = Rect::from_min_size(pos2(0.0, top), vec2(left, 1.0));
                sheet.fill(line, 0, theme.border, Color32::TRANSPARENT);
                top += 1.0;
            }
        }
        // A little air, even when it ends the text.
        sheet.size.y = top + 12.0;
        sheet
    }
}

/// Whether a tag holds blocks or lines of its own, rather than words of a line.
fn outside(tag: &Tag) -> bool {
    !matches!(tag, Tag::Strong | Tag::Emphasis | Tag::Strikethrough | Tag::Link { .. } | Tag::Image { .. })
}

fn inline(event: &Event) -> bool {
    use TagEnd::{Emphasis, Image, Link, Strikethrough, Strong};
    match event {
        Event::Start(tag) => !outside(tag),
        Event::End(tag) => matches!(tag, Strong | Emphasis | Strikethrough | Link | Image),
        event => !matches!(event, Event::Rule),
    }
}

/// Where letters of a text are: a box for each line they are on.
fn rects(galley: &Galley, letters: &Letters) -> Vec<Rect> {
    let mut rects: Vec<Rect> = Vec::new();
    for letter in letters.clone() {
        let from = galley.pos_from_cursor(CCursor::new(letter));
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
    fn a_text_is_cut_at_its_outer_blocks() {
        let cases: [(&str, &[(&str, bool)]); 4] = [
            ("One\n\nTwo", &[("One\n", false), ("Two", false)]),
            ("# Title\nText", &[("# Title\n", true), ("Text", false)]),
            ("- a\n  - b\n- c\n\nEnd", &[("- a\n  - b\n- c\n\n", false), ("End", false)]),
            // An answer that is still coming has a block nobody closed.
            ("```rust\nlet a", &[("```rust\nlet a", false)]),
        ];
        for (text, blocks) in cases {
            let cut: Vec<_> = outer(text).into_iter().map(|(range, heading)| (&text[range], heading)).collect();
            assert_eq!(cut, blocks, "{text:?}");
        }
    }

    #[test]
    fn only_the_last_block_of_a_growing_text_is_laid_out_again() {
        let ctx = egui::Context::default();
        Theme::install(&ctx);
        let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
            let set = Setter { ctx: ui.ctx(), theme: Theme::of(ui.ctx()), words: crate::words::Words::of("en") };
            let mut known = Vec::new();
            prose(&set, "One\n\nTwo", 300.0, Color32::WHITE, &mut known);
            let first = known[0].sheet.clone();
            let grown = prose(&set, "One\n\nTwo and three", 300.0, Color32::WHITE, &mut known);
            assert!(Rc::ptr_eq(&first, &known[0].sheet));
            assert_eq!(known.len(), 2);
            assert!(grown.size.y > first.size.y);
        });
        frame.textures_delta.clear();
    }
}
