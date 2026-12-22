//! Finding what was said. The journal has an index of the words of every message, written in the same change as the
//! message: it gives the few that hold them all, and what they say is then [graded](grade) as the interface expects.

use crate::{
    error::{Result, refuse},
    router::Routes,
    store::View,
};
use api::{
    messages::{Head, Part, Text},
    search::{Found, Match, Search, SearchParams},
};
use std::{cmp::Reverse, collections::HashMap};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

/// How many places are graded, the last ones said. A word that is said everywhere is not what one looks for.
const GRADED: usize = 500;
/// How many letters of a message show around the words that were found.
const SNIPPET: usize = 120;
/// Words this close to one another, in letters, were said together.
const CLOSE: usize = 60;

pub fn routes(routes: &mut Routes) {
    routes.read::<Search>(search);
}

fn search(view: &View, SearchParams { query, limit, include_archived }: SearchParams) -> Result<Found> {
    let limit = limit.unwrap_or(20);
    if query.chars().count() > 200 || !(1..=50).contains(&limit) {
        refuse!("A search has 200 letters at most, and gives 1 to 50 messages.");
    }
    let terms = terms(&query);
    if terms.is_empty() {
        return Ok(Found { query, matches: vec![] });
    }
    // The words are letters and digits, so they need no other care than their quotes.
    let asked = terms.iter().flat_map(|term| term.words.iter().map(|word| (word, !term.exact && is_open(word))));
    let asked = asked.map(|(word, open)| format!("\"{word}\"{}", if open { "*" } else { "" }));
    let sql = "SELECT messages.data, parts.head FROM words
               JOIN parts ON parts.seq = words.rowid
               JOIN messages ON messages.seq = parts.message
               JOIN threads ON threads.id = messages.thread
               WHERE words MATCH ?1 AND (?2 OR NOT threads.archived)
               AND NOT coalesce(threads.data ->> 'incognito' OR threads.data ->> 'incognitoParent', 0)
               ORDER BY words.rowid DESC LIMIT ?3";
    let params = (asked.collect::<Vec<_>>().join(" "), include_archived.unwrap_or(true), GRADED as i64);
    let said = view.all(sql, params, |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?;

    let mut best = HashMap::<_, Match>::new();
    for (head, part) in said {
        let Part::Text(Text { text, more, .. }) = serde_json::from_str(&part)? else { continue };
        let text = more.get("displayText").and_then(|shown| shown.as_str()).unwrap_or(&text);
        let Some((score, snippet)) = grade(text, &terms) else { continue };
        let Head { id, thread_id, role, created_at, .. } = serde_json::from_str(&head)?;
        let found = Match { thread_id, message_id: id, role, snippet, message_created_at: created_at, score };
        if best.get(&id).is_none_or(|before| before.score < score) {
            best.insert(id, found);
        }
    }
    let mut matches = best.into_values().collect::<Vec<_>>();
    matches.sort_by(|a, b| {
        b.score.total_cmp(&a.score).then_with(|| {
            (Reverse(a.message_created_at), a.message_id).cmp(&(Reverse(b.message_created_at), b.message_id))
        })
    });
    matches.truncate(limit);
    Ok(Found { query, matches })
}

/// Something to find: a word, or the start of one, or the words of a phrase between quotes.
#[derive(Debug, PartialEq)]
struct Term {
    words: Vec<String>,
    exact: bool,
}

/// Whether what was typed may be the start of a longer word.
fn is_open(word: &str) -> bool {
    word.chars().count() >= 3
}

/// A phrase is between quotes of any kind, whatever the keyboard types.
fn terms(query: &str) -> Vec<Term> {
    let pieces = query.split(['"', '\u{201c}', '\u{201d}', '\u{ab}', '\u{bb}']).collect::<Vec<_>>();
    let mut terms = vec![];
    for (number, piece) in pieces.iter().enumerate() {
        let words = words(&piece.chars().collect::<Vec<_>>()).into_iter().map(|word| word.value);
        // A quote that is never closed is not one.
        if number % 2 == 1 && number + 1 < pieces.len() {
            terms.extend(Some(Term { words: words.collect(), exact: true }).filter(|term| !term.words.is_empty()));
        } else {
            terms.extend(words.map(|word| Term { words: vec![word], exact: false }));
        }
    }
    terms
}

/// A word of a text, its place in it, and what it is compared by: without its accents and capitals, as the index does.
struct Word {
    start: usize,
    end: usize,
    value: String,
}

fn words(text: &[char]) -> Vec<Word> {
    let mut words: Vec<Word> = vec![];
    for (at, char) in text.iter().enumerate() {
        let goes_on = words.last().is_some_and(|word| word.end == at);
        if !char.is_alphanumeric() && !(goes_on && is_combining_mark(*char)) {
            continue;
        }
        if !goes_on {
            words.push(Word { start: at, end: at, value: String::new() });
        }
        let word = words.last_mut().expect("there is one");
        word.end = at + 1;
        word.value.extend(char.nfd().filter(|char| !is_combining_mark(*char)).flat_map(char::to_lowercase));
    }
    words
}

/// A place where a term is, as good as the word typed whole (3) or only its start (2).
struct Hit {
    term: usize,
    start: usize,
    end: usize,
    quality: u32,
}

/// How well a text answers, and the part of it that does: the closest words that hold every term, by their best hits.
fn grade(text: &str, terms: &[Term]) -> Option<(f64, String)> {
    let body = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect::<Vec<_>>();
    let words = words(&body);
    let mut hits = hits(&words, terms);
    let mut finest = vec![0; terms.len()];
    hits.iter().for_each(|hit| finest[hit.term] = hit.quality.max(finest[hit.term]));
    hits.retain(|hit| hit.quality == finest[hit.term]);
    let (start, end) = closest(&hits, terms.len())?;

    let phrase = terms.iter().flat_map(|term| &term.words).collect::<Vec<_>>();
    let is_phrase = |said: &&[Word]| {
        said.iter().map(|word| &word.value).eq(phrase.iter().copied())
            && said.windows(2).all(|pair| body[pair[0].end..pair[1].start] == [' '])
    };
    let whole = words.windows(phrase.len()).find(is_phrase).filter(|_| terms.len() > 1);
    let together = match whole {
        Some(_) => 200,
        None if terms.len() > 1 && end - start <= CLOSE => 100,
        None => 0,
    };
    let (start, end) = whole.map_or((start, end), |said| (said[0].start, said[said.len() - 1].end));
    let score = f64::from(together) + f64::from(finest.iter().sum::<u32>()) / terms.len() as f64;
    Some((score, snippet(&body, usize::midpoint(start, end))))
}

fn hits(words: &[Word], terms: &[Term]) -> Vec<Hit> {
    let mut hits = vec![];
    for (at, word) in words.iter().enumerate() {
        for (term, Term { words: wanted, exact }) in terms.iter().enumerate() {
            let said = words.get(at..at + wanted.len()).unwrap_or_default();
            if !said.is_empty() && said.iter().map(|word| &word.value).eq(wanted) {
                hits.push(Hit { term, start: word.start, end: said[said.len() - 1].end, quality: 3 });
            } else if !exact && is_open(&wanted[0]) && word.value.starts_with(&wanted[0]) {
                hits.push(Hit { term, start: word.start, end: word.end, quality: 2 });
            }
        }
    }
    hits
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

fn snippet(body: &[char], center: usize) -> String {
    let start = center.saturating_sub(SNIPPET / 2).min(body.len().saturating_sub(SNIPPET));
    let end = body.len().min(start + SNIPPET);
    let shown = body[start..end].iter().collect::<String>();
    let (before, after) = (if start > 0 { "... " } else { "" }, if end < body.len() { " ..." } else { "" });
    format!("{before}{}{after}", shown.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_graded_by_how_close_it_comes() {
        let long = format!("{} needle {}", "a ".repeat(100), "b ".repeat(100));
        let cases = [
            ("Le CAFÉ est prêt", "cafe pret", Some((103.0, "Le CAFÉ est prêt"))),
            ("the café prêt is", "cafe pret", Some((203.0, "the café prêt is"))),
            ("a searchable word", "search", Some((2.0, "a searchable word"))),
            ("a search, then searchable", "search", Some((3.0, "a search, then searchable"))),
            ("one two", "on", None),
            ("two one", "\"one two\"", None),
            ("so one two it is", "\u{ab}one two\u{bb}", Some((3.0, "so one two it is"))),
        ];
        for (text, query, graded) in cases {
            let graded = graded.map(|(score, snippet)| (score, snippet.to_string()));
            assert_eq!(grade(text, &terms(query)), graded, "{query} in {text}");
        }
        let (_, snippet) = grade(&long, &terms("needle")).unwrap();
        assert!(snippet.starts_with("... a a") && snippet.ends_with("b b ...") && snippet.contains(" needle "));
    }

    #[test]
    fn quotes_make_a_phrase_once_closed() {
        let term = |words: &[&str], exact| Term { words: words.iter().map(|word| word.to_string()).collect(), exact };
        assert_eq!(terms("Été \"a b\" c"), [term(&["ete"], false), term(&["a", "b"], true), term(&["c"], false)]);
        assert_eq!(terms("\"open it"), [term(&["open"], false), term(&["it"], false)]);
        assert_eq!(terms(" .. \"\" "), []);
    }
}
