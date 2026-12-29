//! One text that was changed in two places.

use std::ops::Range;

/// The part of a text that is not the same any more, and what is there now.
struct Change<'a> {
    at: Range<usize>,
    now: &'a str,
}

impl<'a> Change<'a> {
    /// Whole words: one that became another is no word with letters added.
    fn of(was: &str, now: &'a str) -> Self {
        let same = |(one, other): &(char, char)| one == other;
        let tall = |(letter, _): (char, char)| letter.len_utf8();
        let mut start: usize = was.chars().zip(now.chars()).take_while(same).map(tall).sum();
        while splits(was, start) || splits(now, start) {
            start -= was[..start].chars().next_back().map_or(0, char::len_utf8);
        }
        let ends = was[start..].chars().rev().zip(now[start..].chars().rev());
        let mut end: usize = ends.take_while(same).map(tall).sum();
        while splits(was, was.len() - end) || splits(now, now.len() - end) {
            end -= was[was.len() - end..].chars().next().map_or(0, char::len_utf8);
        }
        Self { at: start..was.len() - end, now: &now[start..now.len() - end] }
    }
}

/// Whether this place is in the middle of a word.
fn splits(text: &str, at: usize) -> bool {
    let is_in = |letter: Option<char>| letter.is_some_and(char::is_alphanumeric);
    is_in(text[..at].chars().next_back()) && is_in(text[at..].chars().next())
}

/// How much of what they say both begin with, in whole words. What opens something is part of what it opens.
fn begun(one: &str, other: &str) -> usize {
    let same = &one[..Change::of(one, other).at.start];
    if same.len() == one.len() || same.len() == other.len() {
        return same.len();
    }
    let ends = |letter: char| letter.is_alphanumeric() || letter.is_whitespace() || ".,;:!?)]}>".contains(letter);
    let mut same = same.trim_end_matches(|letter| !ends(letter));
    for (opens, closes) in [('[', ']'), ('(', ')'), ('<', '>')] {
        same = same.rfind(opens).filter(|at| !same[*at..].contains(closes)).map_or(same, |at| &same[..at]);
    }
    if same.trim().is_empty() { 0 } else { same.len() }
}

/// Whether two texts that touch would read as one word or one sentence.
fn runs_on(first: &str, last: &str) -> bool {
    let ends = |letter: char| letter.is_alphanumeric() || ".,;:!?)]".contains(letter);
    first.ends_with(ends) && last.starts_with(|letter: char| letter.is_alphanumeric() || "[(".contains(letter))
}

/// What became of `was` both here and there, unless both changed the same words. What was added at the same place in both
/// is there twice, theirs first, but for what they begin with: that is of before one of them went on.
pub(super) fn both(was: &str, ours: &str, theirs: &str) -> Option<String> {
    let (here, there) = (Change::of(was, ours), Change::of(was, theirs));
    if here.at == there.at {
        let same = begun(here.now, there.now);
        if here.now == there.now {
            return Some(ours.into());
        }
        if here.at.is_empty() && same > 0 {
            return both(&[&was[..here.at.start], &here.now[..same], &was[here.at.end..]].concat(), ours, theirs);
        }
    }
    let (first, last) = if there.at.end <= here.at.start {
        (there, here)
    } else if here.at.end <= there.at.start {
        (here, there)
    } else {
        return None;
    };
    let between = &was[first.at.end..last.at.start];
    let line = if between.is_empty() && runs_on(first.now, last.now) { "\n" } else { "" };
    // Each may have its own blank before it.
    let twice = between.is_empty() && first.now.ends_with(' ');
    let then = last.now.strip_prefix(' ').filter(|_| twice).unwrap_or(last.now);
    Some([&was[..first.at.start], first.now, between, line, then, &was[last.at.end..]].concat())
}

/// Whether all of a text is still in this one, with no more than words added at one place.
pub(super) fn is_longer(was: &str, now: &str) -> bool {
    Change::of(was, now).at.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_changed_in_two_places_is_in_one_text() {
        let was = "Un vélo bleu.";
        for (ours, theirs, whole) in [
            ("Un vélo bleu. Vite", "Un vélo bleu. Demain", Some("Un vélo bleu. Demain Vite")),
            ("Un vélo bleu.Vite", "Un vélo bleu.Demain", Some("Un vélo bleu.Demain\nVite")),
            ("Un vélo bleu, vite.", "Deux vélos bleus.", Some("Deux vélos bleus, vite.")),
            ("Un vélo bleu. Vite", "Un vélo bleuté.", Some("Un vélo bleuté. Vite")),
            ("Un vélo bleu, vite.", "Un vélo.", Some("Un vélo, vite.")),
            ("Un vélo bleus.", "Un vélo bleuté.", None),
            ("Un vélo bleu. Vite", "Ce vélo bleu.", Some("Ce vélo bleu. Vite")),
            ("Le vélo bleu.", "Un vélo.", Some("Le vélo.")),
            ("", "Un vélo bleu. Demain", Some(" Demain")),
            ("Un vélè bleu.", "Un vélé bleu.", None),
            ("Un vélo.", "Un vélo.", Some("Un vélo.")),
            ("Un vélo bleu. Vite", "Un vélo bleu. Vite et bien", Some("Un vélo bleu. Vite et bien")),
            ("Un vélo bleu. Vite, là", "Un vélo bleu. Vite et bien", Some("Un vélo bleu. Vite et bien, là")),
            ("Un vélo bleu. (Un)", "Un vélo bleu. (Deux)", Some("Un vélo bleu. (Deux) (Un)")),
            ("Un vélo bleu. [Image 3] ", "Un vélo bleu. [Image 2] ", Some("Un vélo bleu. [Image 2] [Image 3] ")),
            ("Un vélo bleu. [Image 2] a", "Un vélo bleu. [Image 2] b", Some("Un vélo bleu. [Image 2] b\na")),
            ("Un beau vélo bleu.", "Un beau et grand vélo bleu.", Some("Un beau et grand vélo bleu.")),
        ] {
            assert_eq!(both(was, ours, theirs).as_deref(), whole, "{ours:?} and {theirs:?}");
        }
        for (was, now, longer) in [
            ("Un vélo", "Un beau vélo", true),
            ("Un vélo", "Un vélo", true),
            ("Un v", "Un vélo", false),
            ("<1>", "<10><12>", false),
            ("Un vélo", "Un", false),
        ] {
            assert_eq!(is_longer(was, now), longer, "{was:?} and {now:?}");
        }
    }
}
