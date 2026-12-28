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

pub use fences::{Choice, Told, cut};
pub use links::{Target, lined, target};
pub use math::Copied;
pub use words::{bare, inline, plain};

use crate::{
    lit::Ends,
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
    /// How wide it is by itself. One that `fills` its text is laid out again as wide as that is.
    alone: f32,
    fills: bool,
    wide: f32,
    sheet: Rc<Sheet>,
    /// When its first words came, for one that a person saw begin.
    begun: Option<f64>,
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
    let files = told.is_none_or(|told| told.files);
    let (text, formulas) = math::hidden(text);
    let blocks = outer(&text);
    let ends_on_list = blocks.last().is_some_and(|last| last.list);
    // Of what is still written, the paragraph after those known begins now. One laid out again does not.
    let after = match told {
        Some(told) if told.begins => 0,
        Some(told) if told.streams && !known.is_empty() => known.len(),
        _ => usize::MAX,
    };
    let count = blocks.len();
    let begins = |number| (number >= after && number + 1 == count).then(|| set.ctx.input(|input| input.time));
    known.truncate(blocks.len());
    // A bubble is as wide as its words, and what fills it no wider.
    let hugs = told.is_some_and(|told| told.tier == Tier::Answer);
    let lay = |source: &str, fences, width, hugs| {
        let events = TextMergeStream::new(Parser::new_ext(source, options())).peekable();
        let (formulas, ticked, follows, fills) = (&*formulas, None, true, false);
        let mut reader =
            Reader { set, ink, events, ticked, follows, fences, tier, files, formulas, depth: 0, hugs, fills };
        (reader.blocks(width, 0), reader.fills)
    };
    let mut sheet = Sheet::default();
    let (mut before, mut headings) = (None, Vec::new());
    for (number, Outer { range, heading, open, .. }) in blocks.into_iter().enumerate() {
        let source = &text[range];
        let fences = Fences::of(told, number, open);
        let own = math::of(source, &formulas);
        let same = |block: &Block| {
            let same = block.source == source && block.ink == ink && block.fences == fences && block.tier == tier;
            same && block.formulas == own
        };
        if !known.get(number).is_some_and(same) {
            let (sheet, fills) = lay(source, fences, width, hugs);
            let (source, formulas, alone) = (source.into(), own.to_vec(), sheet.size.x);
            let wide = if hugs { alone } else { width };
            let begun = known.get(number).map_or_else(|| begins(number), |block| block.begun);
            known.truncate(number);
            known.push(Block { source, ink, fences, tier, formulas, alone, fills, wide, sheet: Rc::new(sheet), begun });
        }
        headings.push(heading);
    }
    let whole = if hugs { known.iter().map(|block| block.alone).fold(0.0, f32::max).min(width) } else { width };
    for (block, heading) in known.iter_mut().zip(headings) {
        if block.fills && block.wide != whole {
            (block.wide, block.sheet) = (whole, Rc::new(lay(&block.source, block.fences, whole, false).0));
        }
        let gap = match before {
            None => 0.0,
            Some(true) => 8.0,
            Some(false) if heading => 22.0,
            Some(false) => GAP,
        };
        let top = sheet.size.y + gap;
        sheet.begun(block.sheet.clone(), vec2(0.0, top), block.begun);
        before = Some(heading);
    }
    // An answer that ends on a list keeps the room of a block under it.
    if hugs && ends_on_list {
        sheet.size.y += GAP;
    }
    sheet
}

/// An outer block of a text.
struct Outer {
    range: Range<usize>,
    heading: bool,
    list: bool,
    /// Which of its fences nobody closed yet.
    open: Option<usize>,
}

fn outer(text: &str) -> Vec<Outer> {
    let (mut depth, mut blocks, mut fences) = (0, Vec::<Outer>::new(), 0);
    for (event, range) in Parser::new_ext(text, options()).into_offset_iter() {
        if depth == 0 && !matches!(event, Event::End(_)) {
            let heading = matches!(event, Event::Start(Tag::Heading { .. }));
            let list = matches!(event, Event::Start(Tag::List(_)));
            blocks.push(Outer { range: range.clone(), heading, list, open: None });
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
    files: bool,
    /// Those of the whole text.
    formulas: &'b [Formula],
    /// How many lists and quotes hold what is read.
    depth: usize,
    /// Whether what would fill the text is as wide as itself instead, and whether something would.
    hugs: bool,
    fills: bool,
}

/// Past so many lists and quotes in one another only the words of a text are shown: an agent can write thousands.
const DEEPEST: usize = 16;

impl<'a, I: Iterator<Item = Event<'a>>> Reader<'a, '_, I> {
    /// How wide something is that fills its text, and by itself is `alone`.
    fn filled(&mut self, alone: f32, width: f32) -> f32 {
        self.fills = true;
        if self.hugs { alone.min(width) } else { width }
    }

    /// The blocks up to the end of what holds them, that end included.
    fn blocks(&mut self, width: f32, lists: usize) -> Sheet {
        if self.depth > DEEPEST {
            return self.flat(width);
        }
        self.depth += 1;
        let sheet = self.each(width, lists);
        self.depth -= 1;
        sheet
    }

    fn each(&mut self, width: f32, lists: usize) -> Sheet {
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
                    let line = Rect::from_min_size(pos2(0.0, 4.0), vec2(self.filled(1.0, width), 1.0));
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
                    HeadingLevel::H1 => 20.8,
                    HeadingLevel::H2 => 18.4,
                    _ => 17.2,
                };
                // The smallest of them is the quietest too.
                let quiet = self.tier == Tier::Answer && level >= HeadingLevel::H4;
                let ink = if quiet { self.set.theme.muted } else { self.ink };
                let ink = std::mem::replace(&mut self.ink, ink);
                let sheet = self.words(width, Face::Title, size, size * 1.35);
                self.ink = ink;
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
                let mut sheet = self.words(width, Face::Text, self.tier.size(), self.tier.leading());
                sheet.ends(Ends::Paragraph);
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
    use egui::Pos2;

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
            rects.filter(|rect| rect.width() == 13.0).collect()
        };
        let alone = boxes("- [x] One");
        assert_eq!(alone.len(), 1);
        assert_eq!(boxes("- [x] One\n  - Two"), alone);
        assert_eq!(boxes("- [x] One\n\n  - Two\n    - Three"), alone);
        let both = boxes("- [ ] One\n  - [x] Two");
        assert!(both.len() == 2 && both.contains(&alone[0]), "{both:?}");
    }

    #[test]
    fn nothing_is_left_under_a_table() {
        let ctx = egui::Context::default();
        Theme::install(&ctx);
        let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
            let set = Setter { ctx: ui.ctx(), theme: &Theme::of(ui.ctx()), words: crate::words::Words::of("en") };
            let mut known = Vec::new();
            let text = "| One | Two |\n| --- | ---: |\n| Three | 4 |\n\n```ts\nlet five;\n```";
            let whole = prose(&set, text, 640.0, Color32::WHITE, &mut known);
            let tall: Vec<_> = known.iter().map(|block| block.sheet.size.y).collect();
            assert_eq!(tall[0], 65.5, "{tall:?}");
            assert_eq!(whole.size.y, tall[0] + GAP + tall[1], "{tall:?}");
        });
        frame.textures_delta.clear();
    }

    #[test]
    fn of_a_table_of_thousands_only_the_rows_in_sight_are_drawn() {
        let ctx = egui::Context::default();
        Theme::install(&ctx);
        let drawn = |rows: usize| {
            let text = format!("| One | Two |\n| --- | ---: |\n{}", "| Three | 4 |\n".repeat(rows));
            let (mut tall, mut said) = (0.0, 0);
            let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
                let set = Setter { ctx: ui.ctx(), theme: &Theme::of(ui.ctx()), words: crate::words::Words::of("en") };
                let sheet = prose(&set, &text, 640.0, Color32::WHITE, &mut Vec::new());
                (tall, said) = (sheet.size.y, sheet.texts().len());
                ui.set_clip_rect(Rect::from_min_size(Pos2::ZERO, vec2(640.0, 600.0)));
                sheet.draw(ui, ui.scope_id(), Pos2::ZERO, &mut Vec::new());
            });
            frame.textures_delta.clear();
            let words = frame.shapes.iter().filter(|shape| matches!(shape.shape, egui::Shape::Text(_)));
            (tall, said, words.count())
        };
        let (small, large) = (drawn(80), drawn(4_000));
        assert_eq!(large.1, 2 * 4_001, "none is lost");
        assert!(large.2 < 300, "{} are drawn", large.2);
        // Whether its rows are held together or not, one of them is as tall.
        let row = (small.0 + 1.0) / 81.0;
        assert!((large.0 + 1.0 - 4_001.0 * row).abs() < 1.0, "{small:?} {large:?}");
    }

    #[test]
    fn what_is_too_deep_keeps_its_words() {
        let ctx = egui::Context::default();
        Theme::install(&ctx);
        let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
            let set = Setter { ctx: ui.ctx(), theme: &Theme::of(ui.ctx()), words: crate::words::Words::of("en") };
            for sign in ["> ", "- ", "1. > "] {
                let text = format!("{}so *deep*\n\nand after", sign.repeat(10_000));
                let mut known = Vec::new();
                let sheet = prose(&set, &text, 640.0, Color32::WHITE, &mut known);
                assert_eq!(known.len(), 2, "{sign}");
                assert!(sheet.size.y < 2_000.0, "{sign}: {:?}", sheet.size);
                let said: String = known[0].sheet.texts().iter().map(|(_, galley)| galley.text().to_string()).collect();
                assert!(said.contains("so deep"), "{sign}: {said:?}");
            }
        });
        frame.textures_delta.clear();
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

    #[test]
    fn a_paragraph_comes_once_as_it_begins() {
        let ctx = egui::Context::default();
        Theme::install(&ctx);
        let input = egui::RawInput { time: Some(5.0), ..<_>::default() };
        let mut frame = ctx.run_ui(input, |ui| {
            let set = Setter { ctx: ui.ctx(), theme: &Theme::of(ui.ctx()), words: crate::words::Words::of("en") };
            let folds = std::collections::HashSet::new();
            let come = |text: &str, known: &mut Vec<Block>, streams, begins| {
                let told = Told { from: None, folds: &folds, streams, begins, tier: Tier::Answer, files: false };
                answer(&set, text, 300.0, Color32::WHITE, known, Some(&told));
                known.iter().map(|block| block.begun.is_some()).collect::<Vec<_>>()
            };
            let mut known = Vec::new();
            assert_eq!(come("One", &mut known, true, true), [true]);
            known[0].begun = Some(1.0);
            assert_eq!(come("One more\n\nTwo", &mut known, true, false), [true, true]);
            assert_eq!(known[0].begun, Some(1.0), "it began again as it grew");
            assert_eq!(come("One more\n\nTwo", &mut Vec::new(), true, false), [false; 2], "it was only laid out again");
            assert_eq!(come("One more\n\nTwo", &mut Vec::new(), false, false), [false; 2], "it was there");
        });
        frame.textures_delta.clear();
    }
}
