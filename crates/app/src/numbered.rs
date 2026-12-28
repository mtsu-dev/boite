//! `[Image 2]` in a prompt: the second picture that goes with it, as the person and the agent call it. It is one thing
//! in the box: what cuts into it takes all of it, and the numbers follow the pictures.

use egui::{Galley, Rect, pos2, text::CCursor};
use std::ops::Range;

const HEAD: &str = "[Image ";

/// A name of a picture in a text, and which one it means.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub at: Range<usize>,
    pub number: usize,
}

pub fn name(number: usize) -> String {
    format!("{HEAD}{number}]")
}

/// Those that mean one of the first `count` pictures: any other is words.
pub fn tokens(text: &str, count: usize) -> Vec<Token> {
    if count == 0 {
        return Vec::new();
    }
    let token = |(start, _): (usize, &str)| {
        let digits = &text[start + HEAD.len()..];
        let digits = &digits[..digits.find(']')?];
        let is_number = !digits.starts_with('0') && digits.bytes().all(|sign| sign.is_ascii_digit());
        let number = digits.parse().ok().filter(|number| is_number && *number <= count)?;
        Some(Token { at: start..start + HEAD.len() + digits.len() + 1, number })
    };
    text.match_indices(HEAD).filter_map(token).collect()
}

/// Where each is in a text that was laid out, one that a line ends in with its first half.
pub fn places(galley: &Galley, count: usize) -> Vec<(usize, Rect)> {
    let text = galley.text();
    let place = |Token { at, number }: Token| {
        let start = text[..at.start].chars().count();
        let end = start + text[at].chars().count();
        let from = galley.pos_from_cursor(CCursor { prefer_next_row: true, ..CCursor::new(start) });
        let to = galley.pos_from_cursor(CCursor { prefer_next_row: false, ..CCursor::new(end) });
        let right = if from.top() == to.top() { to.right() } else { galley.rect.right() };
        (number, Rect::from_min_max(from.min, pos2(right, from.bottom())))
    };
    tokens(text, count).into_iter().map(place).collect()
}

/// Whether a text says nothing but which pictures it goes with.
pub fn is_only(text: &str, count: usize) -> bool {
    let (tokens, mut from) = (tokens(text, count), 0);
    let mut blank = !tokens.is_empty();
    for Token { at, .. } in tokens {
        blank &= text[from..at.start].trim().is_empty();
        from = at.end;
    }
    blank && text[from..].trim().is_empty()
}

/// Puts the name of a picture in the place of what is selected, apart from the word before it. Returns where the caret
/// goes.
pub fn insert(text: &mut String, at: Range<usize>, number: usize) -> usize {
    let is_apart = text[..at.start].chars().next_back().is_none_or(char::is_whitespace);
    let said = format!("{}{} ", if is_apart { "" } else { " " }, name(number));
    text.replace_range(at.clone(), &said);
    at.start + said.len()
}

/// Forgets a picture out of `count`: its names go, and those of the ones after it are one less. The caret stays where it
/// was among the words.
pub fn forget(text: &mut String, count: usize, number: usize, caret: usize) -> usize {
    follow(text, count, caret, |own| (own != number).then(|| if own > number { own - 1 } else { own }))
}

/// Gives the names their new numbers, once the pictures are others or in another order. The name of one that `to` has
/// nothing for goes. Returns where the caret goes.
pub fn follow(text: &mut String, count: usize, mut caret: usize, to: impl Fn(usize) -> Option<usize>) -> usize {
    for Token { at, number } in tokens(text, count).into_iter().rev() {
        let now = to(number).map(name).unwrap_or_default();
        text.replace_range(at.clone(), &now);
        caret = if caret >= at.end { caret + now.len() - at.len() } else { caret.min(at.start + now.len()) };
    }
    caret
}

/// What an edit that cut into the names of pictures leaves.
#[derive(Debug, PartialEq, Eq)]
pub struct Cut {
    pub text: String,
    pub caret: usize,
    /// The pictures that nothing names any more, the last first, as they were numbered before.
    pub gone: Vec<usize>,
}

/// Where one text differs from another: the part of the first that went, and the part of the second that came. The
/// letters around it can be the same on both sides, so the caret says which of them were typed.
fn changed(before: &str, now: &str, caret: usize) -> (Range<usize>, Range<usize>) {
    let tail = |most: usize| {
        let both = before.chars().rev().zip(now.chars().rev()).take_while(|(one, other)| one == other);
        let mut same = 0;
        for (letter, _) in both {
            if same + letter.len_utf8() > most {
                break;
            }
            same += letter.len_utf8();
        }
        same
    };
    // What is after the caret was there before.
    let after = tail(now.len().saturating_sub(caret).min(before.len()));
    let both = before.chars().zip(now.chars()).take_while(|(one, other)| one == other);
    let same: usize = both.map(|(letter, _)| letter.len_utf8()).sum();
    let start = same.min(before.len() - after).min(now.len() - after);
    (start..before.len() - after, start..now.len() - after)
}

/// What becomes of an edit that took a part of a name: all of it goes, and its picture once no other name means it. None
/// when no name was cut.
pub fn cut(before: &str, now: &str, caret: usize, count: usize) -> Option<Cut> {
    let known = tokens(before, count);
    if known.is_empty() || before == now {
        return None;
    }
    let (went, came) = changed(before, now, caret);
    let is_cut = |token: &&Token| token.at.start < went.end && token.at.end > went.start;
    // Letters typed into a name took nothing: they make words of it.
    let taken: Vec<&Token> = known.iter().filter(|token| !went.is_empty() && is_cut(token)).collect();
    let (first, last) = (taken.first()?, taken.last()?);
    let (start, end) = (went.start.min(first.at.start), went.end.max(last.at.end));
    let typed = &now[came];
    let text = format!("{}{typed}{}", &before[..start], &before[end..]);
    Some(gone(text, start + typed.len(), &taken, count))
}

/// Forgets the pictures that none of these names means any more.
fn gone(mut text: String, mut caret: usize, taken: &[&Token], count: usize) -> Cut {
    let mut numbers: Vec<_> = taken.iter().map(|token| token.number).collect();
    numbers.sort_unstable_by(|one, other| other.cmp(one));
    numbers.dedup();
    let named: Vec<_> = tokens(&text, count).into_iter().map(|token| token.number).collect();
    numbers.retain(|number| !named.contains(number));
    let mut left = count;
    for number in &numbers {
        caret = forget(&mut text, left, *number, caret);
        left -= 1;
    }
    Cut { text, caret, gone: numbers }
}

/// The names in a text that was copied out of a box, once its pictures have other numbers: `to` has the new one of each,
/// by the old one. A name of none of them stays as it is.
pub fn again(text: &str, count: usize, to: impl Fn(usize) -> Option<usize>) -> String {
    let mut text = text.to_string();
    for Token { at, number } in tokens(&text, count).into_iter().rev() {
        if let Some(now) = to(number) {
            text.replace_range(at, &name(now));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_pictures_that_are_there_have_a_name() {
        let text = "see [Image 1] and [Image 12], not [Image 0], [Image 01] or [Image x]";
        let all: Vec<_> = tokens(text, 12).into_iter().map(|token| (&text[token.at], token.number)).collect();
        assert_eq!(all, [("[Image 1]", 1), ("[Image 12]", 12)]);
        assert_eq!((tokens(text, 2).len(), tokens(text, 0).len()), (1, 0));
        assert!(is_only(" [Image 1] [Image 2] ", 2));
        assert!(!is_only("[Image 1] [Image 2]", 1) && !is_only("", 1) && !is_only("so [Image 1]", 1));
    }

    #[test]
    fn a_name_stands_apart_and_the_next_ones_follow() {
        let mut text = "Look".to_string();
        assert_eq!((insert(&mut text, 4..4, 1), &*text), (15, "Look [Image 1] "));
        assert_eq!((insert(&mut text, 15..15, 2), &*text), (25, "Look [Image 1] [Image 2] "));
        assert_eq!((forget(&mut text, 2, 1, 25), &*text), (16, "Look  [Image 1] "));
        let mut other = "é [Image 1]".to_string();
        assert_eq!((forget(&mut other, 1, 1, 0), &*other), (0, "é "));
    }

    #[test]
    fn a_name_that_is_cut_goes_whole_with_its_picture() {
        // Backspace at its end.
        let before = "a [Image 1] b [Image 2] c";
        let cut_one = cut(before, "a [Image 1 b [Image 2] c", 10, 2).unwrap();
        assert_eq!(cut_one, Cut { text: "a  b [Image 1] c".into(), caret: 2, gone: vec![1] });
        // A selection from the middle of one to the middle of the other, typed over.
        let both = cut(before, "a [ImXge 2] c", 6, 2).unwrap();
        assert_eq!(both, Cut { text: "a X c".into(), caret: 3, gone: vec![2, 1] });
        // It is still named elsewhere.
        let twice = cut("[Image 1] [Image 1]", "[Image 1] [Image 1", 18, 1).unwrap();
        assert_eq!(twice, Cut { text: "[Image 1] ".into(), caret: 10, gone: vec![] });
        // Words beside it are words.
        assert_eq!(cut("[Image 1] a", "[Image 1] ", 10, 1), None);
        assert_eq!(cut("[Image 1]", "[Image 1]a", 10, 1), None);
        assert_eq!(cut("[Image 1]", "a[Image 1]", 1, 1), None);
        // All of it at once.
        assert_eq!(cut("[Image 1]", "", 0, 1).unwrap().gone, [1]);
    }

    #[test]
    fn a_name_that_is_pasted_elsewhere_has_the_number_it_has_there() {
        let to = |number| [3, 4].get(number - 1).copied();
        assert_eq!(again("[Image 1], [Image 2] and [Image 1]", 2, to), "[Image 3], [Image 4] and [Image 3]");
    }
}
