//! What is looked for by its words, in any order, whatever their capitals and their accents.

use std::ops::Range;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

/// A text as it is compared.
pub fn plain(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    text.nfd().filter(|sign| !is_combining_mark(*sign)).flat_map(char::to_lowercase).collect()
}

/// Whether a text has every word that is written.
pub fn answers(text: &str, written: &str) -> bool {
    has(&plain(text), &plain(written))
}

/// The same of two that are [`plain`] already.
pub fn has(text: &str, written: &str) -> bool {
    written.split_whitespace().all(|word| text.contains(word))
}

/// Where the written words are in a text, from its start to its end.
pub fn places(text: &str, written: &str) -> Vec<Range<usize>> {
    let (mut low, mut from) = (String::with_capacity(text.len()), Vec::with_capacity(text.len() + 1));
    for (at, sign) in text.char_indices() {
        low.push_str(&plain(sign.encode_utf8(&mut [0; 4])));
        from.resize(low.len(), at);
    }
    from.push(text.len());
    let mut found: Vec<Range<usize>> = Vec::new();
    for word in plain(written).split_whitespace() {
        found.extend(low.match_indices(word).map(|(at, word)| {
            // A letter ends where the next one begins.
            let last = at + word.len();
            let end = from[last..].iter().copied().find(|end| *end > from[last - 1]).unwrap_or(text.len());
            from[at]..end
        }));
    }
    found.sort_by_key(|place| place.start);
    let mut apart: Vec<Range<usize>> = Vec::with_capacity(found.len());
    for place in found {
        match apart.last_mut() {
            Some(last) if place.start <= last.end => last.end = last.end.max(place.end),
            _ => apart.push(place),
        }
    }
    apart
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_found_without_their_accents_and_in_any_order() {
        assert!(answers("Réglages de l'Écran", "ecran reglages"));
        assert!(!answers("Réglages", "reglages clavier"));
        let said = |text: &'static str, written| -> Vec<&str> {
            places(text, written).into_iter().map(|place| &text[place]).collect()
        };
        assert_eq!(said("Été à Évry", "evry ete"), ["Été", "Évry"]);
        assert_eq!(said("banana", "nan ana"), ["anan"], "what overlaps is one place");
    }
}
