//! Which words of a message are in a language: not its code, its paths, its names of files, nor its links.

use std::ops::Range;

/// What a word that is not of a language begins with.
const SIGNS: [&str; 9] = ["@", "/", "#", "$", "<", "\\", "~", ".", "--"];

/// The words to look up, and where they are, in letters.
pub(super) fn words(text: &str) -> Vec<(Range<usize>, String)> {
    let (mut found, mut fenced, mut at) = (Vec::new(), false, 0);
    for line in text.split('\n') {
        let fence = line.trim_start().starts_with("```");
        fenced ^= fence;
        if !fenced && !fence {
            in_line(line, at, &mut found);
        }
        at += line.chars().count() + 1;
    }
    found
}

fn in_line(line: &str, start: usize, found: &mut Vec<(Range<usize>, String)>) {
    let (mut at, mut code) = (start, false);
    for part in line.split(char::is_whitespace) {
        let from = at;
        at += part.chars().count() + 1;
        let ticks = part.matches('`').count();
        if !code && ticks == 0 && !SIGNS.iter().any(|sign| part.starts_with(sign)) {
            let word = part.trim_start_matches(|letter: char| !letter.is_alphanumeric());
            let from = from + part.chars().count() - word.chars().count();
            let word = word.trim_end_matches(|letter: char| !letter.is_alphanumeric());
            if is_word(word) {
                found.push((from..from + word.chars().count(), word.replace('\u{2019}', "'")));
            }
        }
        code ^= ticks % 2 == 1;
    }
}

/// Letters of ours alone, and none of them a capital but the first: the others are names of things or initials.
fn is_word(word: &str) -> bool {
    let mut first = true;
    let plain = word.chars().all(|letter| {
        if matches!(letter, '\'' | '\u{2019}' | '-') {
            first = true;
            return true;
        }
        let ours = letter.is_alphabetic() && (letter < '\u{250}' || ('\u{1e00}'..'\u{1f00}').contains(&letter));
        ours && (!letter.is_uppercase() || std::mem::take(&mut first)) && {
            first = false;
            true
        }
    });
    plain && word.chars().nth(1).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str) -> Vec<String> {
        words(text).into_iter().map(|(_, word)| word).collect()
    }

    #[test]
    fn only_what_is_in_a_language_is_looked_up() {
        assert_eq!(said("Un été, « l\u{2019}Europe »\u{a0}!"), ["Un", "été", "l'Europe"]);
        assert_eq!(said("run `cargo test now` then stop"), ["run", "then", "stop"]);
        assert_eq!(said("see @src/main.rs /help $HOME --flag a.b mainLoop HTTP v2 https://x.example"), ["see"]);
        assert_eq!(said("before\n```\nlet teh = 1;\n```\nafter"), ["before", "after"]);
        assert_eq!(said("**bold** (peut-être)"), ["bold", "peut-être"]);
        assert!(said("Привет 你好").is_empty());
    }

    #[test]
    fn a_word_is_where_it_is_written() {
        let text = "é (teh)\nça va";
        let letters: Vec<char> = text.chars().collect();
        for (place, word) in words(text) {
            assert_eq!(letters[place].iter().collect::<String>(), word);
        }
    }
}
