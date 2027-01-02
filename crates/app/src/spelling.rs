//! What is looked for by its words, in any order, whatever their capitals and their accents.

use std::ops::Range;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

/// A text as it is compared.
pub fn plain(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    let signs = text.nfd().filter(|sign| !is_combining_mark(*sign)).flat_map(char::to_lowercase);
    // Two letters written as one are typed as two.
    signs.collect::<String>().replace('\u{153}', "oe").replace('\u{e6}', "ae")
}

/// Whether a text has every word that is written.
pub fn answers(text: &str, written: &str) -> bool {
    has(&plain(text), &plain(written))
}

/// The same of two that are [`plain`] already.
pub fn has(text: &str, written: &str) -> bool {
    written.split_whitespace().all(|word| text.contains(word))
}

/// How well a text answers to what is written, both [`plain`], or nothing when it does not. The beginning of the text is
/// better than that of a word, which is better than the middle of one, and the first letters of its words come last.
fn worth(text: &str, written: &str) -> Option<i32> {
    if text.starts_with(written) {
        return Some(100);
    }
    if written.contains(char::is_whitespace) {
        // Each word has its place, and the worst of them counts.
        return written.split_whitespace().map(|word| worth(text, word)).min_by_key(|worth| worth.unwrap_or(-1))?;
    }
    let text: Vec<char> = text.chars().collect();
    let begins = |at: usize| at == 0 || text[at - 1].is_whitespace() || "-_/\\.:".contains(text[at - 1]);
    let word: Vec<char> = written.chars().collect();
    if let Some(at) = text.windows(word.len()).position(|part| part == word) {
        return Some(if begins(at) { 80 } else { 60 } - at.min(20) as i32);
    }
    let (mut gaps, mut last) = (0, None);
    for sign in word {
        let after = last.map_or(0, |last| last + 1);
        let follows = last.is_some() && text.get(after) == Some(&sign);
        let next = || (after..text.len()).find(|at| text[*at] == sign && begins(*at));
        gaps += i32::from(last.is_some() && !follows);
        last = Some(if follows { after } else { next()? });
    }
    Some((30 - gaps * 3 - last.unwrap_or(0).min(10) as i32).max(1))
}

/// The same of a line known by several texts, each with what it loses against its name: all that is written is in one of
/// them, or each word in its own. Nothing when it does not answer.
pub fn rank(texts: &[(&str, i32)], written: &str) -> Option<i32> {
    let texts: Vec<_> = texts.iter().map(|(text, less)| (plain(text), less)).collect();
    let best = |word: &str| texts.iter().filter_map(|(text, less)| Some(worth(text, word)? - *less)).max();
    let written = plain(written.trim());
    let whole = best(&written);
    let apart = written.split_whitespace().map(best).min_by_key(|worth| worth.unwrap_or(i32::MIN)).flatten();
    whole.max(apart).filter(|worth| *worth >= 0)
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
    fn the_name_that_begins_so_is_the_best_answer() {
        let of = |name, written| rank(&[(name, 0), ("Attic", 5), ("/home/ada/notes", 15)], written);
        let names = ["Garden", "The garden", "Kindergarden", "Great yard"];
        let worths = names.map(|name| rank(&[(name, 0)], "gard"));
        assert!(worths.is_sorted_by(|one, next| one > next), "{worths:?}");
        assert_eq!(worths[3], None, "letters found here and there are no answer");
        assert!(of("Port the scheduler", "pts").is_some(), "the first letters of its words are one");
        assert!(of("Évier", "evi attic").is_some(), "each word has its own place");
        assert!(of("Garden", "attic") > of("Garden", "notes"), "the machine comes before the folder");
        assert_eq!(of("Garden", "garden cellar"), None);
    }

    #[test]
    fn words_are_found_without_their_accents_and_in_any_order() {
        assert!(answers("Réglages de l'Écran", "ecran reglages"));
        assert!(!answers("Réglages", "reglages clavier"));
        assert!(answers("ŒUVRE", "oeuvre") && answers("oeuvre", "œuvre"));
        let said = |text: &'static str, written| -> Vec<&str> {
            places(text, written).into_iter().map(|place| &text[place]).collect()
        };
        assert_eq!(said("Été à Évry", "evry ete"), ["Été", "Évry"]);
        assert_eq!(said("Un cœur", "coeu"), ["cœu"]);
        assert_eq!(said("banana", "nan ana"), ["anan"], "what overlaps is one place");
    }
}
