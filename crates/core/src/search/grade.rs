//! How well a text answers what is looked for, and the few words of it that show it.

use super::{SNIPPET, Term, plain};
use crate::words;
use std::iter;
use unicode_normalization::char::is_combining_mark;

/// Words this close to one another, in letters, were said together.
const CLOSE: usize = 60;
/// How many letters begin a word, and how many are looked for inside one.
const OPEN: usize = 3;
pub(super) const INSIDE: usize = 4;

/// Whether what was typed may be the start of a longer word.
pub(super) fn is_open(word: &str) -> bool {
    word.chars().count() >= OPEN
}

/// A word of a text, what follows it, and its place in letters.
pub(super) struct Word<'a> {
    pub text: &'a str,
    after: &'a str,
    pub start: usize,
    end: usize,
}

/// How a word has what is wanted.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Has {
    /// It is the word.
    Whole,
    /// This many letters after its start.
    At(usize),
}

impl Word<'_> {
    /// Whether it is the [plain] word that is wanted.
    fn is(&self, wanted: &str) -> bool {
        if self.text.is_ascii() {
            return self.text.eq_ignore_ascii_case(wanted);
        }
        plain(self.text).eq(wanted.chars())
    }

    fn has(&self, wanted: &str) -> Option<Has> {
        if self.is(wanted) {
            return Some(Has::Whole);
        }
        let letters = wanted.chars().count();
        if letters < OPEN {
            return None;
        }
        let at = if self.text.is_ascii() {
            let (said, wanted) = (self.text.as_bytes(), wanted.as_bytes());
            let mut places = said.windows(wanted.len());
            let first = places.next()?.eq_ignore_ascii_case(wanted).then_some(0);
            first.or_else(|| places.position(|place| place.eq_ignore_ascii_case(wanted)).map(|at| at + 1))?
        } else {
            let said = plain(self.text).collect::<String>();
            said[..said.find(wanted)?].chars().count()
        };
        // The letters of a hash, or of an id, say nothing.
        let is_hash = || self.text.len() >= 8 && plain(self.text).all(|letter| matches!(letter, '0'..='9' | 'a'..='f'));
        (at == 0 || letters >= INSIDE && !is_hash()).then_some(Has::At(at))
    }
}

pub(super) fn words(text: &str) -> impl Iterator<Item = Word<'_>> + Clone {
    let (mut rest, mut at) = (text, 0);
    iter::from_fn(move || {
        let (before, from) = rest.split_at(rest.find(char::is_alphanumeric)?);
        let goes_on = |char: char| char.is_alphanumeric() || is_combining_mark(char);
        let (text, after) = from.split_at(from.find(|char| !goes_on(char)).unwrap_or(from.len()));
        let start = at + before.chars().count();
        (rest, at) = (after, start + text.chars().count());
        Some(Word { text, after, start, end: at })
    })
}

/// Where the words of a phrase end, if they are the ones that follow the first. Typed as one, they have one space between
/// them.
fn follow<'a>(first: &Word<'a>, next: impl Iterator<Item = Word<'a>>, phrase: &[&str], as_one: bool) -> Option<usize> {
    let (mut next, mut after, mut end) = (next, first.after, first.end);
    for wanted in phrase {
        let word = next.next().filter(|word| word.is(wanted))?;
        if as_one && !(after.starts_with(' ') && word.start == end + 1) {
            return None;
        }
        (after, end) = (word.after, word.end);
    }
    Some(end)
}

/// A place where a term is, as good as the word typed whole (3), the start of one (2) or the middle of one (1).
struct Hit {
    term: usize,
    start: usize,
    end: usize,
    quality: u32,
}

/// How well a text answers, and the part of it that does: the closest words that hold every term, by their best hits.
pub fn grade(text: &str, terms: &[Term]) -> Option<(f64, String)> {
    let body = words::line(text);
    let phrases =
        terms.iter().map(|term| term.words.iter().map(|word| &**word).collect::<Vec<_>>()).collect::<Vec<_>>();
    let typed = phrases.concat();
    let (mut hits, mut whole) = (vec![], None);
    let mut words = words(&body);
    while let Some(word) = words.next() {
        for (term, phrase) in phrases.iter().enumerate() {
            let hit = |start, end, quality| Hit { term, start, end, quality };
            hits.extend(match word.has(phrase[0]) {
                Some(Has::Whole) => {
                    follow(&word, words.clone(), &phrase[1..], false).map(|end| hit(word.start, end, 3))
                }
                Some(Has::At(at)) if !terms[term].exact => {
                    let start = word.start + at;
                    Some(hit(start, start + phrase[0].chars().count(), if at == 0 { 2 } else { 1 }))
                }
                _ => None,
            });
        }
        if whole.is_none() && terms.len() > 1 && word.is(typed[0]) {
            whole = follow(&word, words.clone(), &typed[1..], true).map(|end| (word.start, end));
        }
    }
    let mut finest = vec![0; terms.len()];
    hits.iter().for_each(|hit| finest[hit.term] = hit.quality.max(finest[hit.term]));
    hits.retain(|hit| hit.quality == finest[hit.term]);
    let (start, end) = closest(&hits, terms.len())?;

    let together = match whole {
        Some(_) => 200,
        None if terms.len() > 1 && end - start <= CLOSE => 100,
        None => 0,
    };
    let (start, end) = whole.unwrap_or((start, end));
    let score = f64::from(together) + f64::from(finest.iter().sum::<u32>()) / terms.len() as f64;
    Some((score, snippet(&body, usize::midpoint(start, end))))
}

/// The shortest stretch with a hit of each term. The hits come in the order of the text.
fn closest(hits: &[Hit], terms: usize) -> Option<(usize, usize)> {
    let (mut counts, mut held, mut left) = (vec![0; terms], 0, 0);
    let mut best: Option<(usize, usize)> = None;
    for hit in hits {
        counts[hit.term] += 1;
        held += usize::from(counts[hit.term] == 1);
        while held == terms {
            let first = &hits[left];
            let end = first.end.max(hit.end);
            if best.is_none_or(|(from, to)| end - first.start < to - from) {
                best = Some((first.start, end));
            }
            counts[first.term] -= 1;
            held -= usize::from(counts[first.term] == 0);
            left += 1;
        }
    }
    best
}

fn snippet(body: &str, center: usize) -> String {
    let letters = body.chars().count();
    let start = center.saturating_sub(SNIPPET / 2).min(letters.saturating_sub(SNIPPET));
    let shown = body.chars().skip(start).take(SNIPPET).collect::<String>();
    let (before, after) = (if start > 0 { "... " } else { "" }, if start + SNIPPET < letters { " ..." } else { "" });
    format!("{before}{}{after}", shown.trim())
}

#[cfg(test)]
mod tests {
    use super::{super::terms, *};

    #[test]
    fn a_text_is_graded_by_how_close_it_comes() {
        let long = format!("{} needle {}", "a ".repeat(100), "b ".repeat(100));
        let cases = [
            ("Le CAFÉ est prêt", "cafe pret", Some((103.0, "Le CAFÉ est prêt"))),
            ("the café prêt is", "cafe pret", Some((203.0, "the café prêt is"))),
            ("a searchable word", "search", Some((2.0, "a searchable word"))),
            ("a researched word", "search", Some((1.0, "a researched word"))),
            ("a researched word", "sea", None),
            ("Un D\u{c9}SAC\u{c9}RATION", "sacer", Some((1.0, "Un D\u{c9}SAC\u{c9}RATION"))),
            ("commit 0feedbac1", "feed", None),
            ("commit feedbac10", "feed", Some((2.0, "commit feedbac10"))),
            ("a search, then searchable", "search", Some((3.0, "a search, then searchable"))),
            ("one two", "on", None),
            ("two one", "\"one two\"", None),
            ("so one two it is", "\u{ab}one two\u{bb}", Some((3.0, "so one two it is"))),
            ("so one, two it is", "\"one two\"", Some((3.0, "so one, two it is"))),
            ("one, two", "one two", Some((103.0, "one, two"))),
            ("one\n  two", "one two", Some((203.0, "one two"))),
            ("cafe\u{301} pre\u{302}t", "caf\u{e9} pret", Some((203.0, "cafe\u{301} pre\u{302}t"))),
            ("CAF\u{c9}S", "caf\u{e9}", Some((2.0, "CAF\u{c9}S"))),
        ];
        for (text, query, graded) in cases {
            let graded = graded.map(|(score, snippet)| (score, snippet.to_string()));
            assert_eq!(grade(text, &terms(query)), graded, "{query} in {text}");
        }
        let (_, snippet) = grade(&long, &terms("needle")).unwrap();
        assert!(snippet.starts_with("... a a") && snippet.ends_with("b b ...") && snippet.contains(" needle "));
    }
}
