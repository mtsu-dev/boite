//! The formulas of a text, in TeX. They are found before it is read as Markdown, which would take their signs for its
//! own, and stand in it as one sign each.

mod copied;
mod form;

pub use copied::{Copied, ROOM, room};
pub use form::{Form, form, shown};

use super::options;
use crate::texts::Text;
use pulldown_cmark::{Event, Parser, Tag};
use std::{borrow::Cow, ops::Range};

pub(super) const NOT_READ: Text = Text("This formula could not be read: {}", "Cette formule n'a pas pu être lue : {}");

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Formula {
    pub tex: String,
    /// As it was written, with what surrounds it.
    pub source: String,
    /// On lines of its own.
    pub display: bool,
}

/// The sign that stands for the first formula, among those that no font has.
const FIRST: u32 = 0xF_0000;
const MOST: usize = 0xFFF0;

/// A text with a sign in the place of each of its formulas. Money and `$PATH` are none: one `$` alone never is.
pub fn hidden(text: &str) -> (Cow<'_, str>, Vec<Formula>) {
    if !["$$", "\\[", "\\("].iter().any(|sign| text.contains(sign)) {
        return (text.into(), Vec::new());
    }
    let codes: Vec<_> = Parser::new_ext(text, options())
        .into_offset_iter()
        .filter(|(event, _)| matches!(event, Event::Code(_) | Event::Start(Tag::CodeBlock(_))))
        .map(|(_, range)| range)
        .collect();
    let (mut said, mut formulas) = (String::new(), Vec::new());
    // Up to where the text is kept, and from where the next one may begin.
    let (mut kept, mut from) = (0, 0);
    while let Some(start) = text[from..].find(['$', '\\']).map(|at| from + at) {
        if formulas.len() == MOST {
            break;
        }
        let next = codes.partition_point(|code| code.end <= start);
        if let Some(code) = codes.get(next).filter(|code| code.start <= start) {
            from = code.end;
            continue;
        }
        let free = codes.get(next).map_or(text.len(), |code| code.start);
        let Some((end, formula)) = alone(text, start, free).or_else(|| within(text, start, free)) else {
            // What a backslash precedes is only a sign.
            let escapes =
                text.as_bytes()[start] == b'\\' && text[start + 1..].starts_with(|sign: char| sign.is_ascii());
            from = start + if escapes { 2 } else { 1 };
            continue;
        };
        said.push_str(&text[kept..start]);
        said.extend(char::from_u32(FIRST + formulas.len() as u32));
        formulas.push(formula);
        (kept, from) = (end, end);
    }
    if formulas.is_empty() {
        return (text.into(), formulas);
    }
    said.push_str(&text[kept..]);
    (said.into(), formulas)
}

/// The formula that begins there and has its lines for itself, with its end.
fn alone(text: &str, start: usize, free: usize) -> Option<(usize, Formula)> {
    let rest = &text[start..];
    let end = if rest.starts_with("$$") { "$$" } else { rest.starts_with("\\[").then_some("\\]")? };
    let line = text[..start].rfind('\n').map_or(0, |at| at + 1);
    if !text[line..start].trim().is_empty() {
        return None;
    }
    let mut to = start;
    for (number, line) in rest.split_inclusive('\n').enumerate() {
        let inside = line.trim_end();
        let from = if number == 0 { 2 } else { 0 };
        to += line.len();
        let Some(at) = inside.get(from..).and_then(|inside| inside.find(end)).map(|at| at + from) else { continue };
        // One that ends before its line does stands among words.
        if at + end.len() < inside.len() {
            return None;
        }
        let to = to - (line.len() - inside.len());
        let lines: Vec<_> = text[start..to].lines().map(str::trim).collect();
        let source = lines.join("\n");
        let tex = source[2..source.len() - 2].trim().to_string();
        return (to <= free && !tex.is_empty()).then_some((to, Formula { tex, source, display: true }));
    }
    None
}

/// The one that begins there and ends on the same line.
fn within(text: &str, start: usize, free: usize) -> Option<(usize, Formula)> {
    let rest = &text[start..];
    let ends = [("$$", "$$", true), ("\\[", "\\]", true), ("\\(", "\\)", false)];
    let (_, end, display) = ends.into_iter().find(|(begin, ..)| rest.starts_with(begin))?;
    let line = rest[2..].split('\n').next()?;
    let at = line.find(end)?;
    let tex = line[..at].trim().to_string();
    let to = start + 2 + at + 2;
    (to <= free && !tex.is_empty()).then(|| (to, Formula { tex, source: text[start..to].into(), display }))
}

/// The number of the formula that a sign stands for.
fn number(sign: char, count: usize) -> Option<usize> {
    let number = u32::from(sign).checked_sub(FIRST)? as usize;
    (number < count).then_some(number)
}

/// The formulas that a part of the text has.
pub fn of<'a>(text: &str, formulas: &'a [Formula]) -> &'a [Formula] {
    if formulas.is_empty() {
        return formulas;
    }
    let numbers = || text.chars().filter_map(|sign| number(sign, formulas.len()));
    let range = numbers().next().zip(numbers().next_back()).map_or(0..0, |(first, last)| first..last + 1);
    formulas.get(range).unwrap_or_default()
}

/// A text as it was written.
pub fn back<'a>(text: &'a str, formulas: &[Formula]) -> Cow<'a, str> {
    if formulas.is_empty() || !text.chars().any(|sign| number(sign, formulas.len()).is_some()) {
        return text.into();
    }
    let mut said = String::new();
    for sign in text.chars() {
        match number(sign, formulas.len()) {
            Some(number) => said.push_str(&formulas[number].source),
            None => said.push(sign),
        }
    }
    said.into()
}

/// Each formula of a text and the words around it, by their places in it.
pub fn cut<'a>(text: &str, formulas: &'a [Formula]) -> Vec<(Range<usize>, Option<&'a Formula>)> {
    let (mut parts, mut from) = (Vec::new(), 0);
    for (at, sign) in text.char_indices().filter(|_| !formulas.is_empty()) {
        if let Some(number) = number(sign, formulas.len()) {
            if from < at {
                parts.push((from..at, None));
            }
            from = at + sign.len_utf8();
            parts.push((at..from, Some(&formulas[number])));
        }
    }
    if from < text.len() {
        parts.push((from..text.len(), None));
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_formula_is_found_where_it_is_one() {
        let found = |text: &str| -> Vec<(String, bool)> {
            let (said, formulas) = hidden(text);
            assert_eq!(back(&said, &formulas).replace(' ', ""), text.replace(' ', ""), "{text:?}");
            formulas.into_iter().map(|formula| (formula.tex, formula.display)).collect()
        };
        let one = |tex: &str, display| vec![(tex.to_string(), display)];
        assert_eq!(found(r"so \( a_1 * b \) is"), one("a_1 * b", false));
        assert_eq!(found("so $$a$$ is"), one("a", true));
        assert_eq!(found("Hi\n$$\n a\n\\\\ b\n$$\nEnd"), one("a\n\\\\ b", true));
        assert_eq!(found("- one\n  \\[\n  x\n  \\]"), one("x", true));
        assert_eq!(found(r"\(a\)\(b\)").len(), 2);
        for none in [
            "It costs $5 or $6, in $PATH",
            "```\n$$a$$\n```",
            r"`\(a\)`",
            r"\\(a\\)",
            "$$\na",
            "$$ $$",
            "\\(a\nb\\)",
            "$$ `a` $$",
            "",
        ] {
            assert!(found(none).is_empty(), "{none:?}");
        }
    }

    #[test]
    fn a_part_has_its_own_formulas() {
        let (said, formulas) = hidden(r"\(a\) and \(b\), then \(c\)");
        let from = said.find("and").unwrap();
        let tex: Vec<_> = of(&said[from..], &formulas).iter().map(|formula| &*formula.tex).collect();
        assert_eq!(tex, ["b", "c"]);
        assert!(of("none", &formulas).is_empty());
        let parts = cut(&said, &formulas).into_iter().map(|(range, formula)| (&said[range], formula.is_some()));
        assert_eq!(parts.filter(|(_, is)| !is).map(|(said, _)| said).collect::<Vec<_>>(), [" and ", ", then "]);
    }
}
