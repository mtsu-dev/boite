//! Finding what was said. The journal has an index of the words of every message, written in the same change as the
//! message, with the names of the files that came with it. It gives the few messages that hold them all, and what they
//! say is then [graded](grade) as the interface expects.

mod grade;

pub use grade::grade;

use crate::{
    error::{Result, refuse},
    router::Routes,
    store::{Db, View},
};
use api::{
    ThreadId, Time,
    messages::Head,
    search::{Found, Match, Search, SearchParams},
};
use grade::{INSIDE, is_open, words};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet, hash_map::Entry},
};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

/// How many letters of a message show around the words that were found.
const SNIPPET: usize = 120;
/// How many messages are looked at, the last ones said. A word that is said everywhere is not what one looks for.
const HELD: usize = 20_000;
/// How many of them are read. Each conversation has its last one read before any has its second.
const READ: usize = 800;
/// A query with more terms than these was copied from somewhere, so one part of a message has them all.
const APART: usize = 6;
/// How many words of the journal may hold the letters of a term.
const HOLDING: usize = 400;

pub fn routes(routes: &mut Routes) {
    routes.read::<Search>(search);
}

fn search(view: &View, SearchParams { query, limit, include_archived }: SearchParams) -> Result<Found> {
    if query.chars().count() > 200 {
        refuse!("query: expected text up to 200 characters");
    }
    let limit = limit.map_or(20, |limit| limit.0 as usize);
    let within = if include_archived.unwrap_or(true) { "1" } else { "NOT archived" };
    let mut matches = matches(view, &terms(&query), Within { threads: within, given: "", most: limit, each: true })?;
    matches.truncate(limit);
    Ok(Found { query, matches })
}

/// Where to look, and for how much.
pub struct Within<'a> {
    /// A condition on the rows of `threads`, where `?1` is what is `given`.
    pub threads: &'a str,
    pub given: &'a str,
    /// Once so many are found, nothing that can only be worse is looked for.
    pub most: usize,
    /// Only the best message of each conversation.
    pub each: bool,
}

/// How a message has the terms. Each is looked for after the ones before it, so that the many words which only begin as
/// one does never hide it.
#[derive(Clone, Copy)]
enum Reach {
    Whole,
    Starts,
    Inside,
}

/// The messages that say these terms, the best first.
pub fn matches(db: &Db, terms: &[Term], within: Within) -> Result<Vec<Match>> {
    if terms.is_empty() {
        return Ok(vec![]);
    }
    let (mut seen, mut found) = (HashSet::new(), HashMap::<String, Match>::new());
    let mut asked = vec![];
    for reach in [Reach::Whole, Reach::Starts, Reach::Inside] {
        if is_enough(&found, reach, terms.len(), within.most) {
            break;
        }
        let next = reach.ask(db, terms)?;
        if next.is_empty() || next == asked {
            continue;
        }
        asked = next;
        for message in places(db, &asked, &within)? {
            if !seen.insert(message) {
                continue;
            }
            let Some(one) = find(db, message, terms)? else { continue };
            let key = if within.each { one.thread_id.to_string() } else { one.message_id.to_string() };
            match found.entry(key) {
                Entry::Vacant(empty) => drop(empty.insert(one)),
                Entry::Occupied(mut held) if order(&one) < order(held.get()) => drop(held.insert(one)),
                Entry::Occupied(_) => {}
            }
        }
    }
    let mut found = found.into_values().collect::<Vec<_>>();
    found.sort_by_key(order);
    Ok(found)
}

/// The best first: by what it is worth, then the last one said.
fn order(found: &Match) -> (Reverse<u64>, Reverse<Time>, api::MessageId) {
    // A thousandth of a point tells apart all that a query can be worth.
    (Reverse((found.score * 1000.0).round() as u64), Reverse(found.message_created_at), found.message_id)
}

/// Whether the best that this can still find would come after what is asked for.
fn is_enough(found: &HashMap<String, Match>, reach: Reach, terms: usize, most: usize) -> bool {
    let least = match reach {
        Reach::Whole => return false,
        Reach::Starts => 2,
        Reach::Inside => 1,
    };
    let together = if terms > 1 { 100.0 } else { 0.0 };
    let best = together + (3 * (terms - 1) + least) as f64 / terms as f64;
    found.values().filter(|found| found.score > best).count() >= most
}

impl Reach {
    /// What the index is asked, for each term. Its words are letters and digits, so they need no care but their quotes.
    fn ask(self, db: &Db, terms: &[Term]) -> Result<Vec<String>> {
        let ask = |term: &Term| -> Result<String> {
            let word = &term.words[0];
            let is_open = !term.exact && is_open(word);
            Ok(match self {
                Self::Whole => term.words.iter().map(|word| format!("\"{word}\"")).collect::<Vec<_>>().join(" AND "),
                _ if !is_open => return Self::Whole.ask(db, std::slice::from_ref(term)).map(|asked| asked.concat()),
                Self::Inside if word.chars().count() >= INSIDE => match holding(db, word)? {
                    none if none.is_empty() => format!("\"{word}\"*"),
                    words => format!("(\"{word}\"* OR \"{}\")", words.join("\" OR \"")),
                },
                Self::Starts | Self::Inside => format!("\"{word}\"*"),
            })
        };
        terms.iter().map(ask).collect()
    }
}

/// The texts of each conversation that have these letters as they are, the last first, for an agent that looks for `v0.3`
/// or for the middle of a name.
pub fn said(db: &Db, letters: &str) -> Result<HashMap<ThreadId, Vec<i64>>> {
    let pieces = words(letters).map(|word| plain(word.text).collect::<String>()).collect::<Vec<_>>();
    let mut asked = vec![];
    for piece in pieces.iter().filter(|piece| piece.chars().count() >= INSIDE) {
        let others = holding(db, piece)?.iter().map(|word| format!(" OR \"{word}\"")).collect::<String>();
        asked.push(format!("(\"{piece}\"*{others})"));
    }
    if asked.is_empty() {
        asked.extend(pieces.iter().map(|piece| format!("\"{piece}\"*")));
    }
    if asked.is_empty() {
        return Ok(HashMap::new());
    }
    // One word has them wherever the index has it. Of several, only the text says whether they are side by side.
    let sql = "SELECT messages.thread, parts.seq FROM words JOIN parts ON parts.seq = words.rowid
                 JOIN messages ON messages.seq = parts.message
               WHERE words MATCH ?1 AND parts.head LIKE '{\"type\":\"text\"%' AND messages.data ->> 'role' <> 'system'
                 AND (?2 OR instr(lower(coalesce(parts.head ->> 'displayText', parts.head ->> 'text')), ?3))
               ORDER BY words.rowid DESC";
    let given = (asked.join(" AND "), pieces.len() == 1, letters.to_lowercase());
    let mut said = HashMap::<_, Vec<_>>::new();
    for (thread, place) in db.all(sql, given, |row| Ok((row.get(0)?, row.get(1)?)))? {
        said.entry(thread).or_default().push(place);
    }
    Ok(said)
}

/// The words of the journal that have these letters after their start, those said most first. What is only the letters
/// of a hash is left out.
fn holding(db: &Db, letters: &str) -> Result<Vec<String>> {
    let sql = "SELECT term FROM vocabulary WHERE instr(term, ?1) > 1
               AND NOT (length(term) >= 8 AND term NOT GLOB '*[^a-f0-9]*') ORDER BY doc DESC LIMIT ?2";
    db.all(sql, (letters, HOLDING as i64), |row| row.get(0))
}

/// The messages that have every term, in one of their parts or in several, in the order to read them.
fn places(db: &Db, asked: &[String], within: &Within) -> Result<Vec<i64>> {
    let (first, others) =
        if asked.len() > APART { (asked.join(" AND "), &[][..]) } else { (asked[0].clone(), &asked[1..]) };
    let has = "AND message IN (SELECT message FROM words JOIN parts ON parts.seq = words.rowid WHERE words MATCH";
    let others_have = (0..others.len()).map(|other| format!("{has} ?{})", other + 4)).collect::<String>();
    let sql = format!(
        "SELECT message, messages.thread FROM words CROSS JOIN parts ON parts.seq = words.rowid
           CROSS JOIN messages ON messages.seq = parts.message
         WHERE words MATCH ?3 AND messages.thread IN (
             SELECT id FROM threads WHERE {} AND NOT coalesce(data ->> 'incognito' OR data ->> 'incognitoParent', 0))
           AND messages.data ->> 'role' <> 'system' {others_have}
         ORDER BY words.rowid DESC LIMIT ?2",
        within.threads
    );
    let params = [&within.given as &dyn rusqlite::ToSql, &(HELD as i64), &first];
    let params = params.into_iter().chain(others.iter().map(|other| other as _)).collect::<Vec<_>>();
    let held = db.all(&sql, &*params, |row| Ok((row.get::<_, i64>(0)?, row.get::<_, ThreadId>(1)?)))?;

    let (mut once, mut turns) = (HashSet::new(), HashMap::<_, usize>::new());
    let mut places = held
        .into_iter()
        .filter(|(message, _)| once.insert(*message))
        .map(|(message, thread)| {
            let turn = turns.entry(thread).or_default();
            *turn += 1;
            (*turn, message)
        })
        .collect::<Vec<_>>();
    places.sort_by_key(|(turn, _)| *turn);
    places.truncate(READ);
    Ok(places.into_iter().map(|(_, message)| message).collect())
}

/// What a message has of the terms, in what it says and in the names of its files.
fn find(db: &Db, message: i64, terms: &[Term]) -> Result<Option<Match>> {
    let said = "SELECT text FROM parts JOIN parts_words ON part = seq WHERE message = ?1 ORDER BY idx";
    let said = db.all(said, [message], |row| row.get::<_, Option<String>>(0))?;
    let said = said.into_iter().flatten().collect::<Vec<_>>().join("\n");
    let Some((score, snippet)) = grade(&said, terms) else { return Ok(None) };
    let Head { id, thread_id, role, created_at, .. } = crate::messages::head(db, message)?;
    Ok(Some(Match { thread_id, message_id: id, role, snippet, message_created_at: created_at, score }))
}

/// Something to find: a word, or the start of one, or the words of a phrase between quotes.
#[derive(Debug, PartialEq)]
pub struct Term {
    words: Vec<String>,
    exact: bool,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_make_a_phrase_once_closed() {
        let term = |words: &[&str], exact| Term { words: words.iter().map(|word| word.to_string()).collect(), exact };
        assert_eq!(terms("Été \"a b\" c"), [term(&["ete"], false), term(&["a", "b"], true), term(&["c"], false)]);
        assert_eq!(terms("\"open it"), [term(&["open"], false), term(&["it"], false)]);
        assert_eq!(terms(" .. \"\" "), []);
    }
}
