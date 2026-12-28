//! What a press takes: the place between two letters, a word at the second one, and a paragraph at the third.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Letter,
    Word,
    Paragraph,
}

/// What a letter goes with.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Word,
    Space,
    Sign,
}

impl Unit {
    pub const fn of(presses: u32) -> Self {
        match presses {
            0 | 1 => Self::Letter,
            2 => Self::Word,
            _ => Self::Paragraph,
        }
    }

    /// Where the one at this letter begins and ends.
    pub fn around(self, text: &str, at: usize) -> [usize; 2] {
        if self == Self::Letter {
            return [at, at];
        }
        let letters: Vec<char> = text.chars().collect();
        let at = at.min(letters.len());
        if self == Self::Paragraph {
            let first = letters[..at].iter().rposition(|letter| *letter == '\n').map_or(0, |end| end + 1);
            let last = letters[at..].iter().position(|letter| *letter == '\n').map_or(letters.len(), |end| at + end);
            return [first, last];
        }
        // At the end of a line it is the word before.
        let ends = letters.get(at).is_none_or(|letter| *letter == '\n');
        let on = if ends { at.saturating_sub(1) } else { at };
        if letters.get(on).is_none_or(|letter| *letter == '\n') {
            return [at, at];
        }
        let kind = kind(&letters, on);
        let same = |nth: &usize| kind != Kind::Sign && letters[*nth] != '\n' && self::kind(&letters, *nth) == kind;
        let first = (0..on).rev().take_while(same).last().unwrap_or(on);
        let last = (on + 1..letters.len()).take_while(same).last().unwrap_or(on);
        [first, last + 1]
    }
}

fn kind(letters: &[char], nth: usize) -> Kind {
    let is_word = |letter: Option<&char>| letter.is_some_and(|letter| letter.is_alphanumeric() || *letter == '_');
    let letter = letters[nth];
    // An apostrophe or a dot inside a word is of it: `isn't`, `app.ts`.
    let joins = matches!(letter, '\'' | '\u{2019}' | '.');
    let is_inside = || nth > 0 && is_word(letters.get(nth - 1)) && is_word(letters.get(nth + 1));
    if is_word(Some(&letter)) || joins && is_inside() {
        Kind::Word
    } else if letter.is_whitespace() {
        Kind::Space
    } else {
        Kind::Sign
    }
}

#[cfg(test)]
mod tests {
    use super::Unit;

    #[test]
    fn a_press_takes_a_word_or_a_paragraph() {
        let text = "It isn't (yet)\nin src/app.ts";
        let took = |unit: Unit, at: usize| {
            let [first, last] = unit.around(text, at);
            text.chars().skip(first).take(last - first).collect::<String>()
        };
        let words = [(0, "It"), (2, " "), (5, "isn't"), (9, "("), (11, "yet"), (14, ")"), (15, "in"), (24, "app.ts")];
        for (at, word) in words {
            assert_eq!(took(Unit::Word, at), word, "at {at}");
        }
        assert_eq!(took(Unit::Word, 99), "app.ts");
        assert_eq!(took(Unit::Paragraph, 14), "It isn't (yet)");
        assert_eq!(took(Unit::Paragraph, 15), "in src/app.ts");
        assert_eq!(Unit::Word.around("", 0), [0, 0]);
    }
}
