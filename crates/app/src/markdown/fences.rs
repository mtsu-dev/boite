//! The fences of a text: code, and what is drawn from its source. One that still comes keeps its height until it is
//! closed, and one that is drawn can be seen as its code.

use super::{
    Outer, Reader, Tier,
    blocks::worded,
    chart,
    drawn::{self, Kind},
    math::{self, Formula, NOT_READ},
    outer,
};
use crate::{
    app::Order,
    runs::Fold,
    sheet::{Act, Look, Setter, Sheet, meta},
    texts::{BLOCK, COPY, OPEN_IT, Text, VIEW},
    theme::{Face, RADIUS_MD, TEXT_BODY, TEXT_META, TEXT_READING, Theme, icon},
    work::Source,
};
use egui::{Align2, Pos2, Rect, pos2, vec2};
use pulldown_cmark::Event;
use std::{borrow::Cow, collections::HashSet};

const CODE: Text = Text("Code", "Code");
const ENLARGE: Text = Text("Enlarge", "Agrandir");
const NOT_DRAWN: Text = Text("This diagram could not be drawn: {}", "Ce diagramme n'a pas pu être dessiné : {}");
/// Around a diagram.
const PAD: f32 = 14.0;
const FORMULA: Text = Text("Formula", "Formule");
const DRAWING: Text = Text("Drawing", "Dessin en cours");
/// How high a drawing is that nobody has seen the end of.
const PENDING: f32 = 96.0;
/// The line over a drawing, where its tools are.
const BAR: f32 = 28.0;
/// The most fences of a block that a person can turn over.
const MOST: usize = 64;

/// What draws a fence, by its name.
enum Drawing {
    Block(Kind),
    Chart,
    Formula,
    Page,
}

/// What a diagram leaves at least to the tools over it.
const TOOLS: f32 = 300.0;

/// A drawing, with its name for who looks at its code, and whether its tools have a line over it.
struct Drawn {
    sheet: Sheet,
    name: Text,
    bar: bool,
}

impl Drawing {
    fn of(named: &str) -> Option<Self> {
        match named.split([' ', ',', '{']).next()? {
            "mermaid" => Some(Self::Chart),
            "math" => Some(Self::Formula),
            "view" => Some(Self::Page),
            name => Kind::of(name).map(Self::Block),
        }
    }

    /// Nothing when it reads as the code it is.
    fn draw(self, set: &Setter, code: &str, width: f32) -> Option<Result<Drawn, String>> {
        Some(match self {
            Self::Block(kind) => {
                Ok(Drawn { sheet: drawn::draw(set, kind, &kind.read(code)?, width), name: BLOCK, bar: true })
            }
            Self::Chart => chart::draw(set, code, width - PAD * 2.0)
                .map(|chart| {
                    let mut sheet = Sheet::default();
                    let ground = Rect::from_min_size(Pos2::ZERO, vec2(width, chart.size.y + PAD * 2.0));
                    sheet.fill(ground, RADIUS_MD, set.theme.code, set.theme.border);
                    sheet.place(&chart, vec2((width - chart.size.x) / 2.0, PAD));
                    sheet.size.x = width;
                    Drawn { sheet, name: chart::DIAGRAM, bar: false }
                })
                .map_err(|why| set.words.fill(NOT_DRAWN, why.say(set.words))),
            Self::Formula => {
                let formula = Formula { tex: code.trim().into(), source: code.into(), display: true };
                let ink = set.theme.foreground;
                math::shown(set, &formula, TEXT_READING, ink, width)
                    .map(|sheet| Drawn { sheet, name: FORMULA, bar: false })
                    .map_err(|why| set.words.fill(NOT_READ, why))
            }
            Self::Page => Ok(Drawn { sheet: page(set, code, width), name: VIEW, bar: false }),
        })
    }
}

/// A page that an answer has in its text, by its title: a browser shows it.
fn page(set: &Setter, code: &str, width: f32) -> Sheet {
    let title = || {
        let at = code.find("<title>")? + "<title>".len();
        Some(code[at..].split_once('<')?.0.trim()).filter(|title| !title.is_empty())
    };
    let name = title().unwrap_or(set.words.say(VIEW));
    let mut sheet = Sheet::default();
    let ground = Rect::from_min_size(Pos2::ZERO, vec2(width, 48.0));
    sheet.fill(ground, RADIUS_MD, set.theme.card, set.theme.border);
    sheet.press(ground, set.words.fill(OPEN_IT, name), Look::Bare, Order::Page(code.into()));
    sheet.mark(Align2::CENTER_CENTER, pos2(23.0, 24.0), set.icon(icon::GLOBE, 16.0, set.theme.muted));
    let name = set.line(name, Theme::text(Face::Medium, TEXT_BODY, set.theme.foreground), width - 130.0);
    sheet.mark(Align2::LEFT_CENTER, pos2(42.0, 24.0), name);
    sheet
}

/// Whose words they are: a part of a message, with what a person opened, and whether more of it comes.
pub struct Told<'a> {
    /// None where nothing is opened.
    pub from: Option<Source>,
    pub folds: &'a HashSet<Fold>,
    pub streams: bool,
    /// Its first words are here for the first time.
    pub begins: bool,
    pub tier: Tier,
    /// The name of a file leads to it.
    pub files: bool,
}

/// What the fences of a block are laid out by, besides their source.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Fences {
    /// The part of a message, and which block of it this is.
    from: Option<(Source, usize)>,
    /// Those that show their code, a bit each.
    over: u64,
    /// The one that nobody closed, and whether its end may still come.
    open: Option<(usize, bool)>,
    /// How many were read.
    read: usize,
}

impl Fences {
    pub fn of(told: Option<&Told>, number: usize, open: Option<usize>) -> Self {
        let Some(told) = told else {
            return Self { open: open.map(|open| (open, false)), ..Self::default() };
        };
        let over = told.folds.iter().filter_map(|fold| match fold {
            Fold::Drawn(from, at) if Some(*from) == told.from && at / MOST == number => Some(1 << (at % MOST)),
            _ => None,
        });
        Self {
            from: told.from.map(|from| (from, number)),
            over: over.fold(0, |all, one: u64| all | one),
            open: open.map(|open| (open, told.streams)),
            read: 0,
        }
    }
}

/// Something an agent chose that nobody asked for, and what the person may have meant instead.
#[derive(Debug, PartialEq)]
pub struct Choice {
    pub chosen: String,
    pub other: Option<String>,
}

/// A text without its closed `decisions`, and what they say: they are told once, under the answer.
pub fn cut(text: &str) -> (Cow<'_, str>, Vec<Choice>) {
    let (mut said, mut choices, mut at) = (String::new(), Vec::new(), 0);
    if !text.contains("decisions") {
        return (text.into(), choices);
    }
    for Outer { range, .. } in outer(text) {
        let source = &text[range.clone()];
        let inside = source.trim_start_matches(['`', '~']);
        let Some((named, rows)) = inside.split_once('\n').filter(|_| inside.len() < source.len()) else { continue };
        if !named.trim().eq_ignore_ascii_case("decisions") || !closed(source) {
            continue;
        }
        let rows = rows.trim_end().rsplit_once('\n').map_or("", |(rows, _)| rows);
        let items = rows.lines().filter_map(|row| Kind::Decisions.read(row)?.pop());
        choices.extend(
            items.map(|item| Choice { chosen: item.title, other: Some(item.detail).filter(|other| !other.is_empty()) }),
        );
        said.push_str(&text[at..range.start]);
        at = range.end;
    }
    if at == 0 {
        return (text.into(), choices);
    }
    said.push_str(&text[at..]);
    said.truncate(said.trim_end().len());
    (said.into(), choices)
}

/// Whether a fence has its end: as many signs as it began with, or more, alone on its last line.
pub fn closed(source: &str) -> bool {
    let source = source.trim_end();
    let Some(sign) = source.chars().next() else { return false };
    let signs = |text: &str| text.chars().take_while(|known| *known == sign).count();
    let last = source.rsplit_once('\n').map(|(_, last)| last.trim_start_matches([' ', '>', '\t']));
    last.is_some_and(|last| signs(last) >= signs(source) && signs(last) == last.chars().count())
}

impl<'a, I: Iterator<Item = Event<'a>>> Reader<'a, '_, I> {
    /// The text of a code, with its end.
    pub(super) fn source(&mut self) -> String {
        let mut code = String::new();
        while let Some(Event::Text(text)) = self.events.next() {
            code.push_str(&text);
        }
        code.truncate(code.trim_end_matches('\n').len());
        math::back(&code, self.formulas).into_owned()
    }

    pub(super) fn fence(&mut self, named: &str, width: f32) -> Sheet {
        let mut code = self.source();
        let nth = self.fences.read;
        self.fences.read += 1;
        let open = self.fences.open.filter(|(open, _)| *open == nth).map(|(_, comes)| comes);
        let (set, chart) = (self.set, matches!(Drawing::of(named), Some(Drawing::Chart)));
        // A small diagram does not widen the bubble it is in.
        let width = if chart && open.is_none() {
            let alone = |chart: Sheet| (chart.size.x + PAD * 2.0).max(TOOLS);
            let alone = if self.hugs { chart::draw(set, &code, width - PAD * 2.0).map_or(width, alone) } else { width };
            self.filled(alone, width)
        } else {
            width
        };
        let drawn = match (Drawing::of(named), open) {
            (Some(_), Some(true)) => return self.pending(width),
            (Some(kind), None) => kind.draw(set, &code, width),
            _ => None,
        };
        // The first signs of its end are none of its lines.
        if open == Some(true) {
            let last = code.rfind('\n').map_or(0, |at| at + 1);
            if last > 0 && matches!(code[last..].trim(), "`" | "``" | "~" | "~~") {
                code.truncate(last - 1);
            }
        }
        let Drawn { sheet: said, name, bar } = match drawn {
            None => return self.code(code, named, width),
            Some(Ok(drawn)) => drawn,
            Some(Err(why)) => {
                let mut sheet = self.code(code, named, width);
                let why = set.text(why, Theme::text(Face::Text, TEXT_META, set.theme.muted), width);
                sheet.text(pos2(0.0, sheet.size.y + 4.0), why);
                return sheet;
            }
        };
        let over = nth < MOST && self.fences.over & 1 << nth != 0;
        let said = if over { self.code(code.clone(), named, width) } else { said };
        let mut sheet = Sheet::default();
        sheet.place(&said, vec2(0.0, if bar { BAR } else { 0.0 }));
        sheet.size.x = width;
        let turn = self.fences.from.filter(|_| nth < MOST).map(|(from, number)| {
            let name = if over { name } else { CODE };
            (set.words.say(name), Act::Does(Order::Fold(Fold::Drawn(from, number * MOST + nth))))
        });
        let larger = (chart && !over).then(|| (set.words.say(ENLARGE), Act::Does(Order::Enlarge(code.clone()))));
        let copy = (set.words.say(COPY), Act::Does(Order::Copy(code)));
        let middle = if bar { BAR / 2.0 } else { 21.0 };
        // A code has its own button to copy it, at the end of its first line.
        if over {
            let copy = meta(set, set.words.say(COPY), set.theme.muted).size().x + 26.0;
            sheet.size.x -= if bar { 0.0 } else { copy };
            worded(set, &mut sheet, middle, turn);
            sheet.size.x = width;
        } else {
            worded(set, &mut sheet, middle, larger.into_iter().chain([copy]).chain(turn));
        }
        sheet
    }

    /// The place of a drawing whose source still comes.
    fn pending(&self, width: f32) -> Sheet {
        let set = self.set;
        let mut sheet = Sheet::default();
        let ground = Rect::from_min_size(Pos2::ZERO, vec2(width, PENDING));
        sheet.fill(ground, RADIUS_MD, set.theme.code, set.theme.border);
        sheet.mark(Align2::CENTER_CENTER, ground.center(), meta(set, set.words.say(DRAWING), set.theme.muted));
        sheet
    }
}

#[cfg(test)]
mod tests {
    use super::{Choice, closed, cut};

    #[test]
    fn what_nobody_asked_for_leaves_the_text() {
        let text = "One\n\n```decisions\nKept *all* | only new ones\na | b | c\nRed\n```\n\nTwo";
        let (said, choices) = cut(text);
        assert_eq!(said, "One\n\n\n\nTwo");
        let choice = |chosen: &str, other: Option<&str>| Choice { chosen: chosen.into(), other: other.map(Into::into) };
        assert_eq!(choices, [choice("Kept *all*", Some("only new ones")), choice("Red", None)]);
        for whole in ["```decisions\nRed", "````\n```decisions\nRed\n```\n````", "Its decisions"] {
            assert_eq!(cut(whole), (whole.into(), Vec::new()), "{whole:?}");
        }
    }

    #[test]
    fn a_fence_ends_with_the_signs_it_began_with() {
        for whole in ["```a\nb\n```", "````\n```\n````\n", "~~~\n~~~~", "```\n> ```", "```a\n  b\n   ```  "] {
            assert!(closed(whole), "{whole:?}");
        }
        for open in ["```", "```a\nb", "```a\nb\n``", "````\n```", "```\n~~~", "```\n```a"] {
            assert!(!closed(open), "{open:?}");
        }
    }
}
