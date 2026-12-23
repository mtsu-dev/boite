//! What is shown already of the texts that Muse writes.
//!
//! It sends each of them in pieces, and whole again when it changes something of them. Only what is new is to be shown.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// How much of each text is shown, by its name.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Drawn(BTreeMap<String, usize>);

impl Drawn {
    /// A piece that comes after the others.
    pub fn piece(&mut self, name: &str, piece: &str) {
        *self.0.entry(name.into()).or_default() += piece.len();
    }

    /// What a whole text has that the pieces did not.
    pub fn rest<'a>(&mut self, name: &str, whole: &'a str) -> &'a str {
        let shown = self.0.entry(name.into()).or_default();
        let rest = whole.get(*shown..).unwrap_or_default();
        *shown += rest.len();
        rest
    }
}

#[cfg(test)]
mod tests {
    use super::Drawn;

    #[test]
    fn a_text_is_shown_once_however_it_comes() {
        // A piece starts with `+`, and anything else is the whole text so far.
        let cases: [(&[&str], &str); 7] = [
            (&["+one ", "+two", "one two"], "one two"),
            (&["one two"], "one two"),
            (&["one", "+ two", "one two three"], "one two three"),
            (&["one two", "one two"], "one two"),
            (&["one two", "one"], "one two"),
            (&["", "+\u{e9}t\u{e9}", "\u{e9}t\u{e9}"], "\u{e9}t\u{e9}"),
            // Cut in the middle of a letter, it is another text: nothing says where the new part starts.
            (&["+a", "\u{e9}"], "a"),
        ];
        for (told, shown) in cases {
            let mut drawn = Drawn::default();
            let show = |told: &&str| match told.strip_prefix('+') {
                Some(piece) => {
                    drawn.piece("a", piece);
                    piece.to_string()
                }
                None => drawn.rest("a", told).to_string(),
            };
            assert_eq!(told.iter().map(show).collect::<String>(), shown, "{told:?}");
        }
    }
}
