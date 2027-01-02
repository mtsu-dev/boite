//! What was understood of a recording before its end. Most models hear a few seconds at a time: the words before the last cut
//! stay until they are heard again with what is around them, and the next ones follow. Others write the whole text while it is
//! made.

use super::asks::Of;
use std::mem;

#[derive(Default)]
pub(super) struct Understood {
    /// The words that had their last hearing. Then those of each piece that still waits for it, with where the piece ends,
    /// as a count of samples. Then those that can still change, and where they begin.
    sure: String,
    settled: Vec<(usize, String)>,
    tail: String,
    pub from: usize,
    /// How far it was listened to, and how far the words in the box go.
    pub heard: usize,
    written: usize,
    /// Where what waits for its last hearing begins: the words before are sure, or the person's, who changed them.
    pub rest: usize,
    /// The whole text when its words were last written, and that of the words the person took.
    whole: String,
    taken: String,
}

impl Understood {
    /// All that was understood so far and is not the person's, with this hearing of the last seconds.
    pub fn so_far(&mut self, text: &str, to: usize, cut: bool) -> String {
        self.heard = to;
        self.tail = text.into();
        if cut {
            self.settled.push((to, mem::take(&mut self.tail)));
            self.from = to;
        }
        self.words()
    }

    /// The same once what comes before this sample had its last hearing.
    pub fn settles(&mut self, text: &str, to: usize) -> String {
        self.sure = self.last(text);
        self.settled.retain(|(end, _)| *end > to);
        if self.from < to {
            self.from = to;
            self.tail.clear();
        }
        self.heard = self.heard.max(to);
        self.rest = to;
        self.words()
    }

    /// All of it with this hearing of what was left.
    pub fn last(&self, text: &str) -> String {
        joined([&*self.sure, text].into_iter())
    }

    fn words(&self) -> String {
        let settled = self.settled.iter().map(|(_, text)| &**text);
        joined([&*self.sure].into_iter().chain(settled).chain([&*self.tail]))
    }

    /// Where a piece ends, and no word with it.
    pub fn cuts(&self) -> impl Iterator<Item = usize> {
        self.settled.iter().map(|(end, _)| *end)
    }

    /// No word of it was ever written.
    pub const fn is_nothing(&self) -> bool {
        self.written == 0 && self.whole.is_empty() && self.taken.is_empty()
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
            self.sure.clear();
            self.settled.clear();
            self.tail.clear();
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

fn joined<'a>(texts: impl Iterator<Item = &'a str>) -> String {
    texts.filter(|text| !text.is_empty()).collect::<Vec<_>>().join(" ")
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
    fn a_part_that_is_heard_again_takes_the_place_of_its_pieces() {
        let mut understood = Understood::default();
        understood.so_far("one", 10, true);
        understood.so_far("to", 20, true);
        understood.so_far("three", 30, true);
        understood.so_far("for", 35, false);
        assert_eq!(understood.cuts().collect::<Vec<_>>(), [10, 20, 30]);
        assert_eq!(understood.settles("One, two", 20), "One, two three for");
        assert_eq!((understood.rest, understood.from, understood.heard), (20, 30, 35));
        assert!(understood.write(TAPE, "One, two three for", |_, _| true));
        assert_eq!(understood.so_far("four", 38, false), "One, two three four");
        assert_eq!(understood.last("three, four."), "One, two three, four.");
        // The person has those, and what comes next follows.
        assert!(!understood.write(TAPE, "One, two three four", |_, _| false));
        assert_eq!((understood.rest, understood.from, understood.heard), (35, 35, 35));
        assert_eq!((&*understood.last("five"), &*understood.so_far("five", 40, false)), ("five", "five"));
        // One that ends in the middle of a piece leaves nothing of it.
        assert_eq!(understood.settles("Five", 39), "Five");
        assert_eq!((understood.rest, understood.from, understood.heard), (39, 39, 40));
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
