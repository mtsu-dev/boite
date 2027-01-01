//! What was understood of a recording before its end. Most models hear a few seconds at a time: the words before the last cut
//! stay until the end, and the next ones follow. Others write the whole text while it is made.

use super::asks::Of;
use std::mem;

#[derive(Default)]
pub(super) struct Understood {
    /// Where the words that can still change begin, as a count of samples, and the words before them.
    pub from: usize,
    settled: String,
    /// How far it was listened to, and how far the words in the box go.
    pub heard: usize,
    written: usize,
    /// Where what is still to be written begins: the words before are the person's, who changed them.
    pub rest: usize,
    /// The whole text when its words were last written, and that of the words the person took.
    whole: String,
    taken: String,
}

impl Understood {
    /// All that was understood so far and is not the person's, with this hearing of the last seconds.
    pub fn so_far(&mut self, text: &str, to: usize, cut: bool) -> String {
        let between = if self.settled.is_empty() || text.is_empty() { "" } else { " " };
        let words = [&*self.settled, between, text].concat();
        self.heard = to;
        if cut {
            (self.settled, self.from) = (words.clone(), to);
        }
        words
    }

    /// Has these words written. Says no when the person changed those before: what follows them is still to be heard.
    /// `put` also learns whether the words go on with the last one of the person's, without a space.
    pub fn write(&mut self, of: Of, text: &str, mut put: impl FnMut(&str, bool) -> bool) -> bool {
        if let Of::Tape { .. } = of {
            if put(text, false) {
                self.written = self.heard;
                return true;
            }
            (self.rest, self.from, self.heard) = (self.written, self.written, self.written);
            self.settled.clear();
            return false;
        }
        let (words, joined) = after(&self.taken, text);
        if !words.is_empty() && !put(words, joined) {
            self.taken = mem::take(&mut self.whole);
            let (more, joined) = after(&self.taken, text);
            if !more.is_empty() {
                put(more, joined);
            }
        }
        self.whole = text.into();
        true
    }
}

/// What a text says after the words already taken from it, from a whole word on when those have changed since. Then whether
/// it goes on with the last of them.
fn after<'a>(taken: &str, text: &'a str) -> (&'a str, bool) {
    let same = taken.chars().zip(text.chars()).take_while(|(one, other)| one == other);
    let same: usize = same.map(|(letter, _)| letter.len_utf8()).sum();
    let goes_on = same == taken.len() || same == text.len();
    let from = if goes_on || text[same..].starts_with(' ') { same } else { text[..same].rfind(' ').unwrap_or(0) };
    let rest = &text[from..];
    (rest.trim(), goes_on && same > 0 && !rest.starts_with(char::is_whitespace))
}

#[cfg(test)]
mod tests {
    use super::{Of, Understood, after};

    const TAPE: Of = Of::Tape { to: 0, cut: false };

    #[test]
    fn the_words_before_a_cut_stay_and_those_after_follow() {
        let mut understood = Understood::default();
        assert_eq!(understood.so_far("one", 4, false), "one");
        assert!(understood.write(TAPE, "one", |_, _| true));
        assert_eq!(understood.so_far("one two", 11, true), "one two");
        assert_eq!((understood.from, understood.heard), (11, 11));
        assert_eq!(understood.so_far("", 12, false), "one two");
        assert_eq!(understood.so_far("three", 14, false), "one two three");
        // What was in the box ended at the fourth sample.
        assert!(!understood.write(TAPE, "one two three", |_, _| false));
        assert_eq!((understood.rest, understood.from, understood.heard), (4, 4, 4));
        assert_eq!(understood.so_far("two", 14, false), "two");
    }

    #[test]
    fn of_a_text_that_grows_only_what_follows_the_words_taken_is_written() {
        let mut understood = Understood::default();
        let mut says = |text: &str, answers: &[bool]| {
            let mut put = Vec::new();
            understood.write(Of::Stream, text, |words, _| {
                put.push(words.to_string());
                answers[put.len() - 1]
            });
            put
        };
        assert_eq!(says("Bonjour le", &[true]), ["Bonjour le"]);
        assert_eq!(says("Bonjour le monde", &[false, true]), ["Bonjour le monde", "monde"]);
        assert_eq!(says("Bonjour le monde. \u{c7}a", &[true]), ["monde. \u{c7}a"]);
        assert_eq!(says("Bonsoir le monde", &[true]), ["Bonsoir le monde"]);
        assert!(says("Bonjour le", &[]).is_empty());
    }

    #[test]
    fn what_goes_on_with_the_last_word_taken_has_no_space_before_it() {
        for (taken, text, more) in [
            ("", "Bonj", ("Bonj", false)),
            ("Bonj", "Bonjour le", ("our le", true)),
            ("le monde", "le monde, \u{e7}a", (", \u{e7}a", true)),
            ("le monde", "le monde est", ("est", false)),
            ("le mondes", "le monde est", ("est", false)),
            ("le mondes", "le mondial", ("mondial", false)),
            ("le monde est", "le monde", ("", false)),
        ] {
            let (words, joined) = after(taken, text);
            assert_eq!((words, joined && !words.is_empty()), more, "{taken:?} then {text:?}");
        }
    }
}
