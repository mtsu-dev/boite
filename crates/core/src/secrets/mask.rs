//! Covers a secret in whatever the core hears, without holding the secret.
//!
//! A [`Mark`] tells a value from any other text and says nothing else of it but its length and its first letters. It
//! outlives the value, for a program that was given one may print it long after, and it goes with the core.
//!
//! What comes in pieces goes through a [`Mask`], which keeps back an end that may be the start of a value until the
//! rest shows what it is.

use crate::order;
use parking_lot::RwLock;
use ring::{
    hmac::{self, HMAC_SHA256, Key, Tag},
    rand::SystemRandom,
};
use std::{borrow::Cow, mem::take};
use zeroize::Zeroizing;

/// A shorter value is part of too many innocent words.
pub const SHORTEST: usize = 8;
/// How much of a value its mark has in clear. That tells where one may start, and little of a key: most start with the
/// name of who made them.
const START: usize = 4;

/// What stands for a value that is not said to be one of the agent's keys.
pub const REDACTED: &str = "[redacted]";

struct Mark {
    /// What stands in its place.
    cover: String,
    start: [u8; START],
    len: usize,
    tag: Tag,
}

/// Every value that was ever held, as far as it takes to know it again.
pub struct Known {
    key: Key,
    /// The longest first: a value may start with another one.
    marks: RwLock<Vec<Mark>>,
}

impl Default for Known {
    fn default() -> Self {
        let key = Key::generate(HMAC_SHA256, &SystemRandom::new()).expect("the system has randomness");
        Self { key, marks: RwLock::default() }
    }
}

impl Known {
    /// A key that a person lent, under the name it has.
    pub fn learn(&self, name: &str, value: &str) {
        self.mark(&format!("•••• ({name})"), value);
    }

    /// Something that a server of the owner needs, which has no name an agent would know.
    pub fn redact(&self, value: &str) {
        self.mark(REDACTED, value);
    }

    fn mark(&self, cover: &str, value: &str) {
        if value.len() < SHORTEST {
            return;
        }
        let mut marks = self.marks.write();
        for form in forms(value) {
            let tag = hmac::sign(&self.key, form.as_bytes());
            marks.retain(|mark| mark.tag.as_ref() != tag.as_ref());
            let start = *form.as_bytes().first_chunk().expect("it is not that short");
            marks.push(Mark { cover: cover.into(), start, len: form.len(), tag });
        }
        order::by_key(&mut marks, |mark| std::cmp::Reverse(mark.len));
    }

    /// A text that is all there.
    pub fn over<'a>(&self, text: &'a str) -> Cow<'a, str> {
        if self.marks.read().is_empty() { Cow::Borrowed(text) } else { Cow::Owned(self.cover(text, true).0) }
    }

    /// The text without the values in it, and how far that goes: up to where one may start that is not all there, if
    /// more is to come.
    fn cover(&self, text: &str, is_all: bool) -> (String, usize) {
        let marks = self.marks.read();
        let (mut covered, mut at, mut from) = (String::with_capacity(text.len()), 0, 0);
        while let rest @ [_, ..] = &text.as_bytes()[at..] {
            let start = &rest[..rest.len().min(START)];
            let mut near = marks.iter().filter(|mark| mark.start.starts_with(start)).peekable();
            // A value starts with a whole letter, so this is a place to cut a text at.
            if !is_all && near.peek().is_some_and(|mark| mark.len > rest.len()) {
                break;
            }
            let is = |mark: &&Mark| {
                rest.get(..mark.len).is_some_and(|there| hmac::verify(&self.key, there, mark.tag.as_ref()).is_ok())
            };
            if let Some(mark) = near.find(is) {
                covered += &text[from..at];
                covered += &mark.cover;
                at += mark.len;
                from = at;
            } else {
                at += 1;
            }
        }
        covered += &text[from..at];
        (covered, at)
    }
}

/// A value as it is, and as programs write it.
fn forms(value: &str) -> Vec<Zeroizing<String>> {
    let quoted = |text: &str| {
        let whole = Zeroizing::new(serde_json::to_string(text).expect("a text serialises"));
        Zeroizing::new(whole[1..whole.len() - 1].to_string())
    };
    let json = quoted(value);
    vec![
        Zeroizing::new(value.to_string()),
        // As a terminal ends its lines.
        Zeroizing::new(value.replace("\r\n", "\n").replace('\n', "\r\n")),
        encoded(value),
        argument(value),
        argument(&json),
        quoted(&json),
        json,
    ]
}

/// As in the command line of a process of Windows, which is one text: a quote has a `\` before it, and one more for each
/// that stood there.
fn argument(value: &str) -> Zeroizing<String> {
    let (mut argument, mut slashes) = (Zeroizing::new(String::with_capacity(2 * value.len())), 0);
    for letter in value.chars() {
        if letter == '"' {
            argument.extend(std::iter::repeat_n('\\', slashes + 1));
        }
        slashes = if letter == '\\' { slashes + 1 } else { 0 };
        argument.push(letter);
    }
    argument
}

/// As in an address.
fn encoded(value: &str) -> Zeroizing<String> {
    let mut encoded = Zeroizing::new(String::with_capacity(3 * value.len()));
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            encoded.push(byte.into());
        } else {
            encoded.push('%');
            encoded.extend([byte >> 4, byte & 15].map(|half| char::from(b"0123456789ABCDEF"[usize::from(half)])));
        }
    }
    encoded
}

/// The end of a text that comes in pieces, as long as it may be the start of a value.
#[derive(Default)]
pub struct Mask(String);

impl Mask {
    pub fn over(&mut self, known: &Known, piece: impl Into<String>) -> String {
        let piece = piece.into();
        if self.0.is_empty() && known.marks.read().is_empty() {
            return piece;
        }
        self.0 += &piece;
        let (covered, end) = known.cover(&self.0, false);
        self.0.drain(..end);
        covered
    }

    pub fn holds(&self) -> bool {
        !self.0.is_empty()
    }

    /// Nothing more comes: what was kept back is no value, unless it is one that is shorter than it could have been.
    pub fn rest(&mut self, known: &Known) -> String {
        known.over(&take(&mut self.0)).into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "sk-Key/9 é\"\\\nend+1";

    fn known(values: &[(&str, &str)]) -> Known {
        let known = Known::default();
        values.iter().for_each(|(name, value)| known.learn(name, value));
        known
    }

    /// What comes out of `text` cut at these places.
    fn cut(known: &Known, text: &str, at: &[usize]) -> String {
        let (mut mask, mut out, mut from) = (Mask::default(), String::new(), 0);
        for end in at.iter().copied().chain([text.len()]) {
            out += &mask.over(known, &text[from..end]);
            from = end;
        }
        out + &mask.rest(known)
    }

    #[test]
    fn a_value_never_passes_wherever_it_is_cut() {
        let known = known(&[("KEY", KEY), ("LONG", &format!("{KEY}-and-more")), ("PLAIN", "abcabcabd")]);
        let json = serde_json::to_string(KEY).unwrap();
        let json = json.trim_matches('"');
        let twice = serde_json::to_string(json).unwrap();
        let cases = [
            KEY,
            json,
            twice.trim_matches('"'),
            "sk-Key/9 é\"\\\r\nend+1",
            "sk-Key%2F9%20%C3%A9%22%5C%0Aend%2B1",
            // In the command line of a process of Windows: as it is, and as a file `.env` has it.
            "sk-Key/9 é\\\"\\\nend+1",
            r#"sk-Key/9 é\\\"\\\nend+1"#,
            "abcabcabd",
        ];
        for value in cases {
            let name = if value.starts_with("abc") { "PLAIN" } else { "KEY" };
            // What starts like a value on both sides of it, too.
            let text = format!("é sk-sk {value}{value}sk-Ke abcabc");
            let wanted = format!("é sk-sk •••• ({name})•••• ({name})sk-Ke abcabc");
            assert_eq!(known.over(&text), wanted);
            let places: Vec<_> = (0..=text.len()).filter(|at| text.is_char_boundary(*at)).collect();
            assert_eq!(cut(&known, &text, &places), wanted, "letter by letter");
            for (index, first) in places.iter().enumerate() {
                for second in &places[index..] {
                    assert_eq!(cut(&known, &text, &[*first, *second]), wanted, "cut at {first} and {second}");
                }
            }
        }
        assert_eq!(cut(&known, &format!("{KEY}-and-more."), &[KEY.len()]), "•••• (LONG).");
        assert_eq!(cut(&known, &format!("{KEY}-and-les"), &[KEY.len()]), "•••• (KEY)-and-les");
    }

    #[test]
    fn the_rest_is_left_as_it_is() {
        let text = "secret sk-Key/9 e";
        assert_eq!(cut(&Known::default(), text, &[7]), text);
        let known = known(&[("KEY", KEY), ("SHORT", "secret")]);
        assert_eq!(cut(&known, text, &[9, 12]), text, "neither the start of one nor one that is too short");
        let mut mask = Mask::default();
        assert_eq!((mask.over(&known, "a sk"), mask.holds()), ("a ".into(), true));
        assert_eq!((mask.over(&known, "y"), mask.holds()), ("sky".into(), false));
    }
}
