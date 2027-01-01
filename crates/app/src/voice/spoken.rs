//! The words of one dictation in the text of their box, written there while they are spoken: from the caret on, in the place
//! of what was selected. Each better hearing of them replaces the one before. The person may write meanwhile: around the
//! words, these follow. Inside them, the words are theirs from then on, and what is said next comes after.

use std::{mem, ops::Range};

pub(super) struct Spoken {
    /// Where the words are in the text as it was last seen.
    at: Range<usize>,
    /// How many of these letters are the space that keeps the next word apart.
    trail: usize,
    last: String,
    /// What was selected, and gives its place to the words.
    replaced: String,
    is_written: bool,
    /// The person made the words before these theirs: a caret beside them is where they write.
    taken: bool,
    /// The text before the first of them.
    before: String,
}

impl Spoken {
    pub fn new(text: &str, at: Range<usize>) -> Self {
        let (replaced, before) = (text[at.clone()].into(), String::new());
        Self { at, trail: 0, last: text.into(), replaced, is_written: false, taken: false, before }
    }

    /// What an undo is to bring back: all of the words, and what was typed while they came, are one thing to undo.
    pub fn before(&self) -> &str {
        &self.before
    }

    /// Puts these words in the place of those before them, and says what is then selected. Nothing, when the person took
    /// those: then nothing is written. Those that are `joined` go on with the word before them.
    pub fn write(
        &mut self,
        text: &mut String,
        selected: Range<usize>,
        (words, joined): (&str, bool),
    ) -> Option<Range<usize>> {
        if self.follow(text) {
            return None;
        }
        let (before, after) = (&text[..self.at.start], &text[self.at.end..]);
        let left = if joined || before.is_empty() || before.ends_with(char::is_whitespace) { "" } else { " " };
        let right = if after.starts_with(char::is_alphanumeric) { " " } else { "" };
        let now = [before, left, words, right, after].concat();
        let end = before.len() + left.len() + words.len();
        // Only a caret at the end of the words goes along with them: one that the person put elsewhere stays with the letters
        // it was beside.
        let (stays, until) = (self.is_written || self.taken, self.at.end - self.trail);
        let moved = |at: usize| match at {
            at if at < self.at.start || at == self.at.start && stays => at,
            at if at > until => at + now.len() - text.len(),
            at if at < until && self.is_written => now.floor_char_boundary(at.min(end)),
            _ => end,
        };
        let selected = moved(selected.start)..moved(selected.end);
        (self.at.end, self.trail) = (end + right.len(), right.len());
        let had = mem::replace(text, now.clone());
        if !mem::replace(&mut self.is_written, true) {
            self.before = had;
        }
        self.last = now;
        Some(selected)
    }

    /// Takes the words out again and puts back what they replaced. Says what is then selected, when something changed.
    pub fn discard(&mut self, text: &mut String, selected: Range<usize>) -> Option<Range<usize>> {
        if !self.is_written || self.follow(text) {
            return None;
        }
        text.replace_range(self.at.clone(), &self.replaced);
        self.is_written = false;
        let back = self.at.start + self.replaced.len();
        let moved = |at: usize| match at {
            at if at < self.at.start => at,
            at if at > self.at.end => at - self.at.end + back,
            _ => back,
        };
        Some(moved(selected.start)..moved(selected.end))
    }

    /// Goes along with what was written around the words since. Says whether the words themselves were changed.
    fn follow(&mut self, now: &str) -> bool {
        if self.last == now {
            return false;
        }
        let was = mem::replace(&mut self.last, now.into());
        let same = |(one, other): &(char, char)| one == other;
        let long = |(letter, _): (char, char)| letter.len_utf8();
        let head: usize = was.chars().zip(now.chars()).take_while(same).map(long).sum();
        let tail: usize = was.chars().rev().zip(now.chars().rev()).take_while(same).map(long).sum();
        let Range { start, end } = self.at;
        // What was before the end of them in the old text, and how far the new one is from there.
        let moved = |at: usize| now.len() - (was.len() - at);
        if tail >= was.len() - start {
            self.at = moved(start)..moved(end);
            return false;
        }
        if head >= end {
            return false;
        }
        let changed = was.len() - tail.min(was.len().min(now.len()) - head);
        let from = moved((end - mem::take(&mut self.trail)).max(changed));
        (self.at, self.replaced) = (from..from, String::new());
        self.taken = self.is_written && !now.is_empty();
        mem::take(&mut self.is_written)
    }
}

#[cfg(test)]
mod tests {
    use super::Spoken;
    use std::ops::Range;

    /// A box, with `|` at its caret or around what is selected.
    struct Text {
        text: String,
        selected: Range<usize>,
    }

    impl Text {
        fn new(marked: &str) -> (Self, Spoken) {
            let ends: Vec<_> = marked.match_indices('|').enumerate().map(|(nth, (at, _))| at - nth).collect();
            let text = marked.replace('|', "");
            let selected = ends[0]..ends[ends.len() - 1];
            let spoken = Spoken::new(&text, selected.clone());
            (Self { text, selected }, spoken)
        }

        fn hears(&mut self, spoken: &mut Spoken, words: &str) -> bool {
            self.goes_on(spoken, (words, false))
        }

        fn goes_on(&mut self, spoken: &mut Spoken, words: (&str, bool)) -> bool {
            let selected = spoken.write(&mut self.text, self.selected.clone(), words);
            selected.map(|selected| self.selected = selected).is_some()
        }

        fn gives_up(&mut self, spoken: &mut Spoken) {
            self.selected = spoken.discard(&mut self.text, self.selected.clone()).expect("words to take out");
        }

        /// The person replaces this, or writes at the end.
        fn types(&mut self, piece: &str, by: &str) {
            let at = if piece.is_empty() { self.text.len() } else { self.text.find(piece).unwrap() };
            self.text.replace_range(at..at + piece.len(), by);
            self.selected = at + by.len()..at + by.len();
        }

        fn shows(&self) -> String {
            let Range { start, end } = self.selected;
            let middle = if start == end { "|".into() } else { format!("|{}|", &self.text[start..end]) };
            [&self.text[..start], &middle, &self.text[end..]].concat()
        }
    }

    #[test]
    fn the_words_come_at_the_caret_each_hearing_in_the_place_of_the_one_before() {
        for (marked, first, then) in [
            ("|", "deux|", "deux mots|"),
            ("Voil\u{e0}|", "Voil\u{e0} deux|", "Voil\u{e0} deux mots|"),
            ("Voil\u{e0} |", "Voil\u{e0} deux|", "Voil\u{e0} deux mots|"),
            ("\u{e9}t\u{e9}|, hiver", "\u{e9}t\u{e9} deux|, hiver", "\u{e9}t\u{e9} deux mots|, hiver"),
            ("un |trois", "un deux| trois", "un deux mots| trois"),
            ("un |seul| mot", "un deux| mot", "un deux mots| mot"),
        ] {
            let (mut text, mut spoken) = Text::new(marked);
            assert!(text.hears(&mut spoken, "deux"));
            assert_eq!(text.shows(), first);
            assert!(text.hears(&mut spoken, "deux mots"));
            assert_eq!((&*text.shows(), spoken.before()), (then, &*marked.replace('|', "")));
            text.gives_up(&mut spoken);
            assert_eq!(text.text, marked.replace('|', ""));
        }
    }

    #[test]
    fn what_the_person_writes_around_the_words_stays_and_so_does_their_caret() {
        let (mut text, mut spoken) = Text::new("Hello.|");
        text.types("", " And");
        text.hears(&mut spoken, "one");
        assert_eq!(text.shows(), "Hello. And one|");
        text.types("", ", typed");
        text.hears(&mut spoken, "one two");
        assert_eq!(text.shows(), "Hello. And one two, typed|");
        text.types("Hello", "Good evening");
        text.hears(&mut spoken, "one two three");
        assert_eq!(text.shows(), "Good evening|. And one two three, typed");
        text.selected = 0..text.text.len();
        text.hears(&mut spoken, "one");
        assert_eq!(text.shows(), "|Good evening. And one, typed|");
        // Given up, the caret stays with its letters too.
        text.types("typed", "by hand");
        text.gives_up(&mut spoken);
        assert_eq!(text.shows(), "Good evening. And, by hand|");
    }

    #[test]
    fn a_caret_or_a_selection_inside_the_words_stays_there_and_so_does_one_that_corrects_their_end() {
        let (mut text, mut spoken) = Text::new("|");
        text.hears(&mut spoken, "send it to Jon tonight");
        text.selected = 11..14;
        text.hears(&mut spoken, "send it to Jon tonight please");
        assert_eq!(text.shows(), "send it to |Jon| tonight please");
        // The sixth byte is the middle of a letter here.
        text.hears(&mut spoken, "\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}");
        text.selected = 5..5;
        text.hears(&mut spoken, "send it to Jon");
        text.types("Jon", "Jo");
        assert!(!text.hears(&mut spoken, "send it to Jon tomorrow") && text.hears(&mut spoken, "tomorrow"));
        assert_eq!(text.shows(), "send it to Jo| tomorrow");
        text.types("Jo", "John");
        text.hears(&mut spoken, "tomorrow at two");
        assert_eq!(text.shows(), "send it to John| tomorrow at two");
    }

    #[test]
    fn words_that_the_person_changes_are_theirs_and_the_next_ones_come_after() {
        let (mut text, mut spoken) = Text::new("Say |now");
        text.hears(&mut spoken, "for two");
        text.types("for", "four");
        assert!(!text.hears(&mut spoken, "for two more"));
        assert_eq!(text.text, "Say four two now");
        assert!(text.goes_on(&mut spoken, ("ish", true)));
        assert_eq!(text.text, "Say four twoish now");
        assert!(text.hears(&mut spoken, "more"));
        assert_eq!((&*text.text, spoken.before()), ("Say four two more now", "Say four two now"));
        // What is discarded is what was still a hearing, and nothing of what is the person's.
        text.gives_up(&mut spoken);
        assert_eq!(text.text, "Say four two now");
        // A letter of two bytes that only ends like the one it replaces.
        let (mut text, mut spoken) = Text::new("|");
        text.hears(&mut spoken, "\u{e9}");
        text.types("\u{e9}", "\u{129}");
        assert!(!text.hears(&mut spoken, "a") && text.hears(&mut spoken, "b"));
        assert_eq!(text.text, "\u{129} b");
    }

    #[test]
    fn a_box_that_was_emptied_takes_only_what_is_said_next() {
        let (mut text, mut spoken) = Text::new("|");
        text.hears(&mut spoken, "sent already");
        (text.text, text.selected) = (String::new(), 0..0);
        assert!(!text.hears(&mut spoken, "sent already and more"));
        assert_eq!(text.text, "");
        text.hears(&mut spoken, "and more");
        assert_eq!(text.text, "and more");
    }
}
