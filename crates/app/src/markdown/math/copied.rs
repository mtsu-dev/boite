//! What is copied of a formula. One letter keeps its room among the words, with a number before it that nobody sees:
//! once they are copied, what was written stands in the place of both.

use egui::{Context, FullOutput, OutputCommand, Plugin};
use std::{cell::RefCell, collections::HashMap};

/// What keeps the room of a formula: no line ends beside it.
pub const ROOM: char = '\u{a0}';
/// The digits of a number, which take no room.
const DIGITS: [char; 4] = ['\u{2061}', '\u{2062}', '\u{2063}', '\u{2064}'];
/// How many of them a number has.
const LONG: usize = 8;
/// As many formulas as there are numbers.
const MOST: usize = 1 << (2 * LONG);

#[derive(Default)]
struct Written {
    numbers: HashMap<String, usize>,
    sources: Vec<String>,
}

thread_local! {
    static WRITTEN: RefCell<Written> = RefCell::default();
}

/// The letters that stand among the words for a formula that was written so.
pub fn room(source: &str) -> String {
    let number = WRITTEN.with_borrow_mut(|written| {
        if let Some(number) = written.numbers.get(source) {
            return Some(*number);
        }
        let number = written.sources.len();
        (number < MOST).then(|| {
            written.numbers.insert(source.into(), number);
            written.sources.push(source.into());
            number
        })
    });
    let digits = number.into_iter().flat_map(|number| (0..LONG).map(move |at| DIGITS[number >> (2 * at) & 3]));
    digits.chain([ROOM]).collect()
}

/// The words with their formulas as they were written, if they have any.
fn whole(text: &str) -> Option<String> {
    let is_digit = |letter: char| DIGITS.contains(&letter);
    let (mut said, mut rest) = (String::new(), text);
    while let Some(at) = rest.find(is_digit) {
        said.push_str(&rest[..at]);
        let digits: String = rest[at..].chars().take_while(|letter| is_digit(*letter)).collect();
        rest = &rest[at + digits.len()..];
        let places = digits.chars().filter_map(|letter| DIGITS.iter().position(|digit| *digit == letter));
        let number = places.enumerate().fold(0, |number, (at, digit)| number | digit << (2 * at.min(LONG)));
        // Half of a number says nothing: the selection began within it.
        let source =
            (digits.chars().count() == LONG).then(|| WRITTEN.with_borrow(|all| all.sources.get(number).cloned()));
        if let Some((source, after)) = source.flatten().zip(rest.strip_prefix(ROOM)) {
            said.push_str(&source);
            rest = after;
        }
    }
    (rest.len() < text.len()).then(|| said + rest)
}

/// Gives the words that are copied their formulas back.
pub struct Copied;

impl Plugin for Copied {
    fn debug_name(&self) -> &'static str {
        "formulas"
    }

    fn output_hook(&mut self, _: &Context, output: &mut FullOutput) {
        for command in &mut output.platform_output.commands {
            if let OutputCommand::CopyText(text) | OutputCommand::TextSelectionSettled(text) = command
                && let Some(whole) = whole(text)
            {
                *text = whole;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copied_words_have_their_formulas() {
        let (one, other) = (room(r"\(a^2\)"), room(r"$$b$$"));
        assert_ne!(one, other);
        assert_eq!(room(r"\(a^2\)"), one, "one number each");
        let text = format!("So {one} holds\u{a0}: {other}{one}.");
        assert_eq!(whole(&text).as_deref(), Some("So \\(a^2\\) holds\u{a0}: $$b$$\\(a^2\\)."));
        assert_eq!(whole("Nothing\u{a0}: here"), None);
        // One letter less, and it is a space as before.
        assert_eq!(whole(&one[3..]).as_deref(), Some("\u{a0}"));
    }
}
