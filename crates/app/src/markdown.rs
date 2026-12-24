//! Markdown, laid out. A text is cut into its outer blocks, and one that did not change keeps its sheet: an answer that
//! streams lays out only its end.

mod blocks;

use crate::{
    app::Order,
    sheet::{Look, Setter, Sheet, extent},
    theme::{Face, LEADING_READING, RADIUS_SM, TEXT_READING, Theme},
};
use egui::{
    Color32, Galley, Margin, Rect, pos2,
    text::{CCursor, LayoutJob, TextWrapping},
    vec2,
};
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::{iter::Peekable, ops::Range, rc::Rc, sync::Arc};

const GAP: f32 = 12.0;
const ITEM_GAP: f32 = 4.0;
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
    fn a_box_is_that_of_its_own_item() {
        let ctx = egui::Context::default();
        Theme::install(&ctx);
        let boxes = |text: &str| -> Vec<Rect> {
            let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
                let set = Setter { ctx: ui.ctx(), theme: Theme::of(ui.ctx()), words: crate::words::Words::of("en") };
                prose(&set, text, 300.0, Color32::WHITE, &mut Vec::new()).paint(ui.painter(), pos2(0.0, 0.0));
            });
            frame.textures_delta.clear();
            let rects = frame.shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect) => Some(rect.rect),
                _ => None,
            });
            rects.filter(|rect| rect.width() == 14.0).collect()
        };
        let alone = boxes("- [x] One");
        assert_eq!(alone.len(), 1);
        assert_eq!(boxes("- [x] One\n  - Two"), alone);
        assert_eq!(boxes("- [x] One\n\n  - Two\n    - Three"), alone);
        let both = boxes("- [ ] One\n  - [x] Two");
        assert!(both.len() == 2 && both.contains(&alone[0]), "{both:?}");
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
