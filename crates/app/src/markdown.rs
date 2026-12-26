//! Markdown, laid out. A text is cut into its outer blocks, and one that did not change keeps its sheet: an answer that
//! streams lays out only its end.

mod blocks;
pub mod chart;
mod drawn;
mod fences;
mod links;
mod math;
mod values;
mod words;

pub use blocks::tools;
pub use fences::{Choice, Told, cut};
pub use links::{Target, lined};
pub use words::{bare, inline, plain};

use crate::{
    sheet::{Setter, Sheet},
    theme::{Face, LEADING_READING, TEXT_BODY, TEXT_READING},
};
use egui::{Color32, Rect, pos2, vec2};
use fences::Fences;
use math::Formula;
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd, TextMergeStream};
use std::{iter::Peekable, ops::Range, rc::Rc};

const GAP: f32 = 12.0;
const ITEM_GAP: f32 = 4.0;
/// A block and the text it was laid out from.
pub struct Block {
    source: String,
    ink: Color32,
    fences: Fences,
    tier: Tier,
    /// What the signs in its text stand for.
    formulas: Vec<Formula>,
    sheet: Rc<Sheet>,
}

/// How large a text is read.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Tier {
    #[default]
    Answer,
    /// One that stands beside what is said: smaller, and what is ticked in it is struck.
    Plan,
}

impl Tier {
    const fn size(self) -> f32 {
        if matches!(self, Self::Answer) { TEXT_READING } else { TEXT_BODY }
    }

    const fn leading(self) -> f32 {
        if matches!(self, Self::Answer) { LEADING_READING } else { 21.0 }
    }
}

fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
}

/// Lays a text out, with the blocks known from the last time.
pub fn prose(set: &Setter, text: &str, width: f32, ink: Color32, known: &mut Vec<Block>) -> Sheet {
    answer(set, text, width, ink, known, None)
}

/// The same for what an agent says, where a person can see a drawing as its code.
pub fn answer(
    set: &Setter,
    text: &str,
    width: f32,
    ink: Color32,
    known: &mut Vec<Block>,
    told: Option<&Told>,
) -> Sheet {
    let tier = told.map(|told| told.tier).unwrap_or_default();
    let (text, formulas) = math::hidden(text);
    let blocks = outer(&text);
    known.truncate(blocks.len());
    let mut sheet = Sheet::default();
    let mut before = None;
    for (number, Outer { range, heading, open }) in blocks.into_iter().enumerate() {
        let source = &text[range];
        let fences = Fences::of(told, number, open);
        let own = math::of(source, &formulas);
        let same = |block: &Block| {
            let same = block.source == source && block.ink == ink && block.fences == fences && block.tier == tier;
            same && block.formulas == own
        };
        if !known.get(number).is_some_and(same) {
            let events = TextMergeStream::new(Parser::new_ext(source, options())).peekable();
            let formulas = &*formulas;
            let mut reader = Reader { set, ink, events, ticked: None, follows: true, fences, tier, formulas };
            let block = Block {
                source: source.into(),
                ink,
                fences,
                tier,
                formulas: own.to_vec(),
                sheet: Rc::new(reader.blocks(width, 0)),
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
        sheet.part(known[number].sheet.clone(), vec2(0.0, top));
        before = Some(heading);
    }
    sheet
}

/// An outer block of a text.
struct Outer {
    range: Range<usize>,
    heading: bool,
    /// Which of its fences nobody closed yet.
    open: Option<usize>,
}

fn outer(text: &str) -> Vec<Outer> {
    let (mut depth, mut blocks, mut fences) = (0, Vec::<Outer>::new(), 0);
    for (event, range) in Parser::new_ext(text, options()).into_offset_iter() {
        if depth == 0 && !matches!(event, Event::End(_)) {
            let heading = matches!(event, Event::Start(Tag::Heading { .. }));
            blocks.push(Outer { range: range.clone(), heading, open: None });
            fences = 0;
        }
        match event {
            Event::Start(tag) => {
                depth += 1;
                if matches!(tag, Tag::CodeBlock(CodeBlockKind::Fenced(_))) {
                    if let Some(block) = blocks.last_mut().filter(|_| !fences::closed(&text[range])) {
                        block.open = Some(fences);
                    }
                    fences += 1;
                }
            }
            Event::End(_) => depth -= 1,
            _ => {}
        }
    }
    blocks
}

struct Reader<'a, 'b, I: Iterator<Item = Event<'a>>> {
    set: &'b Setter<'b>,
    ink: Color32,
    events: Peekable<I>,
    /// The box that the item being read begins with, and whether it is ticked.
    ticked: Option<bool>,
    /// Whether every item of its list before this one is ticked.
    follows: bool,
    fences: Fences,
    tier: Tier,
    /// Those of the whole text.
    formulas: &'b [Formula],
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
                _ => self.words(width, Face::Text, self.tier.size(), self.tier.leading()),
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
                    _ if self.tier == Tier::Plan => 15.0,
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
            Tag::CodeBlock(CodeBlockKind::Fenced(named)) => self.fence(&named, width),
            Tag::CodeBlock(CodeBlockKind::Indented) => {
                let code = self.source();
                self.code(code, "", width)
            }
            Tag::Table(sides) => self.table(&sides, width),
            // Paragraphs, and what this window gives no form of its own.
            _ => {
                let sheet = self.words(width, Face::Text, self.tier.size(), self.tier.leading());
                self.events.next();
                sheet
            }
        }
    }
}

/// Whether a tag holds blocks or lines of its own, rather than words of a line.
fn outside(tag: &Tag) -> bool {
    !matches!(tag, Tag::Strong | Tag::Emphasis | Tag::Strikethrough | Tag::Link { .. } | Tag::Image { .. })
}

fn is_inline(event: &Event) -> bool {
    use TagEnd::{Emphasis, Image, Link, Strikethrough, Strong};
    match event {
        Event::Start(tag) => !outside(tag),
        Event::End(tag) => matches!(tag, Strong | Emphasis | Strikethrough | Link | Image),
        event => !matches!(event, Event::Rule),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Theme;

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
            let cut: Vec<_> = outer(text).into_iter().map(|block| (&text[block.range], block.heading)).collect();
            assert_eq!(cut, blocks, "{text:?}");
        }
    }

    #[test]
    fn a_box_is_that_of_its_own_item() {
        let ctx = egui::Context::default();
        Theme::install(&ctx);
        let boxes = |text: &str| -> Vec<Rect> {
            let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
                let set = Setter { ctx: ui.ctx(), theme: &Theme::of(ui.ctx()), words: crate::words::Words::of("en") };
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
            let set = Setter { ctx: ui.ctx(), theme: &Theme::of(ui.ctx()), words: crate::words::Words::of("en") };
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
