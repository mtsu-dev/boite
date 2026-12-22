//! Finding what was said. The journal has an index of the words of every message, written in the same change as the
//! message: it gives the few that hold them all, and what they say is then [graded](grade) as the interface expects.

use crate::{
    error::{Result, refuse},
    router::Routes,
    store::{Db, View},
};
use api::{
    messages::{Head, Part, Text},
    search::{Found, Match, Search, SearchParams},
};
use rusqlite::ToSql;
use std::{cmp::Reverse, collections::HashMap, iter};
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
    let filter = "(?2 OR NOT threads.archived)";
    let mut matches = matches(view, &terms, filter, include_archived.unwrap_or(true))?;
    matches.truncate(limit);
    Ok(Found { query, matches })
}

/// The messages that say these terms, the best first, in the conversations that a filter on `?2` lets through.
pub fn matches(db: &Db, terms: &[Term], filter: &str, given: impl ToSql) -> Result<Vec<Match>> {
    // The words are letters and digits, so they need no other care than their quotes.
    let asked = terms.iter().flat_map(|term| term.words.iter().map(|word| (word, !term.exact && is_open(word))));
    let asked = asked.map(|(word, open)| format!("\"{word}\"{}", if open { "*" } else { "" }));
    let sql = format!(
        "SELECT messages.data, parts.head FROM words
               JOIN parts ON parts.seq = words.rowid
               JOIN messages ON messages.seq = parts.message
               JOIN threads ON threads.id = messages.thread
               WHERE words MATCH ?1 AND {filter}
               AND NOT coalesce(threads.data ->> 'incognito' OR threads.data ->> 'incognitoParent', 0)
               ORDER BY words.rowid DESC LIMIT ?3"
    );
    let params = (asked.collect::<Vec<_>>().join(" "), given, GRADED as i64);
    // Graded as they come: all of them at once can be a lot of text.
    let graded = db.all(&sql, params, |row| {
        let (head, part) = (row.get_ref(0)?.as_str()?, row.get_ref(1)?.as_str()?);
        Ok(find(head, part, terms))
    })?;
    let mut best = HashMap::<_, Match>::new();
    for found in graded {
        let Some(found) = found? else { continue };
        if best.get(&found.message_id).is_none_or(|before| before.score < found.score) {
            best.insert(found.message_id, found);
        }
    }
    let mut matches = best.into_values().collect::<Vec<_>>();
    matches.sort_by(|a, b| {
        b.score.total_cmp(&a.score).then_with(|| {
            (Reverse(a.message_created_at), a.message_id).cmp(&(Reverse(b.message_created_at), b.message_id))
        })
    });
    Ok(matches)
}

/// What a part of a message has of the terms.
fn find(head: &str, part: &str, terms: &[Term]) -> Result<Option<Match>> {
    let Part::Text(Text { text, more, .. }) = serde_json::from_str(part)? else { return Ok(None) };
    let text = more.get("displayText").and_then(|shown| shown.as_str()).unwrap_or(&text);
    let Some((score, snippet)) = grade(text, terms) else { return Ok(None) };
    let Head { id, thread_id, role, created_at, .. } = serde_json::from_str(head)?;
    Ok(Some(Match { thread_id, message_id: id, role, snippet, message_created_at: created_at, score }))
}

/// Something to find: a word, or the start of one, or the words of a phrase between quotes.
#[derive(Debug, PartialEq)]
pub struct Term {
    words: Vec<String>,
    exact: bool,
}

/// Whether what was typed may be the start of a longer word.
fn is_open(word: &str) -> bool {
    word.chars().count() >= 3
}

/// A phrase is between quotes of any kind, whatever the keyboard types.
pub fn terms(query: &str) -> Vec<Term> {
    let pieces = query.split(['"', '\u{201c}', '\u{201d}', '\u{ab}', '\u{bb}']).collect::<Vec<_>>();
    let mut terms = vec![];
    for (number, piece) in pieces.iter().enumerate() {
        let words = words(piece).map(|word| plain(word.text).collect());
        // A quote that is never closed is not one.
        if number % 2 == 1 && number + 1 < pieces.len() {
            terms.extend(Some(Term { words: words.collect(), exact: true }).filter(|term| !term.words.is_empty()));
        } else {
            terms.extend(words.map(|word| Term { words: vec![word], exact: false }));
        }
    }
    terms
}

/// A text without its accents and capitals, as the index has it.
pub fn plain(text: &str) -> impl Iterator<Item = char> {
    text.nfd().filter(|char| !is_combining_mark(*char)).flat_map(char::to_lowercase)
}

/// A word of a text, what follows it, and its place in letters.
struct Word<'a> {
    text: &'a str,
    after: &'a str,
    start: usize,
    end: usize,
}

impl Word<'_> {
    /// Whether it is the [plain] word that is wanted, or only begins as it does.
    fn is(&self, wanted: &str) -> Option<bool> {
        if self.text.is_ascii() {
            let start = self.text.as_bytes().get(..wanted.len())?;
            return start.eq_ignore_ascii_case(wanted.as_bytes()).then_some(self.text.len() == wanted.len());
        }
        let mut said = plain(self.text);
        wanted.chars().all(|char| said.next() == Some(char)).then(|| said.next().is_none())
    }
}

fn words(text: &str) -> impl Iterator<Item = Word<'_>> + Clone {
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
        let word = next.next().filter(|word| word.is(wanted) == Some(true))?;
        if as_one && !(after.starts_with(' ') && word.start == end + 1) {
            return None;
        }
        (after, end) = (word.after, word.end);
    }
    Some(end)
}

/// A place where a term is, as good as the word typed whole (3) or only its start (2).
struct Hit {
    term: usize,
    start: usize,
    end: usize,
    quality: u32,
}

/// How well a text answers, and the part of it that does: the closest words that hold every term, by their best hits.
pub fn grade(text: &str, terms: &[Term]) -> Option<(f64, String)> {
    let body = flat(text);
    let phrases =
        terms.iter().map(|term| term.words.iter().map(|word| &**word).collect::<Vec<_>>()).collect::<Vec<_>>();
    let typed = phrases.concat();
    let (mut hits, mut whole) = (vec![], None);
    let mut words = words(&body);
    while let Some(word) = words.next() {
        for (term, phrase) in phrases.iter().enumerate() {
            let hit = |end, quality| Hit { term, start: word.start, end, quality };
            hits.extend(match word.is(phrase[0]) {
                Some(true) => follow(&word, words.clone(), &phrase[1..], false).map(|end| hit(end, 3)),
                Some(false) if !terms[term].exact && is_open(phrase[0]) => Some(hit(word.end, 2)),
                _ => None,
            });
        }
        if whole.is_none() && terms.len() > 1 && word.is(typed[0]) == Some(true) {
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

/// A text on one line.
fn flat(text: &str) -> String {
    let mut line = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        if !line.is_empty() {
            line.push(' ');
        }
        line += word;
    }
    line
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

    #[test]
    fn quotes_make_a_phrase_once_closed() {
        let term = |words: &[&str], exact| Term { words: words.iter().map(|word| word.to_string()).collect(), exact };
        assert_eq!(terms("Été \"a b\" c"), [term(&["ete"], false), term(&["a", "b"], true), term(&["c"], false)]);
        assert_eq!(terms("\"open it"), [term(&["open"], false), term(&["it"], false)]);
        assert_eq!(terms(" .. \"\" "), []);
    }
}
