//! Finding what was said. The journal has an index of the words of every message, written in the same change as the
//! message, with the names of the files that came with it. It gives the few messages that hold them all, and what they
//! say is then [graded](grade) as the interface expects.

mod grade;

pub use grade::grade;

use crate::{
    error::{Result, refuse},
    order,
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
/// How many places are looked at, the last ones said. What is said everywhere is not what one looks for.
const HELD: usize = 20_000;
/// How many when those before are not where one looks.
const PASSED: usize = 100_000;
/// How many messages are read at most. Each conversation has its last one read before any has its second.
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
        // How many were found that nothing from here on comes before.
        let best = reach.best(terms.len());
        let mut firsts = found.values().filter(|found| found.score > best).count();
        if firsts >= within.most {
            break;
        }
        let next = reach.ask(db, terms)?;
        if next == asked {
            continue;
        }
        asked = next;
        for message in places(db, &asked, &within)? {
            if firsts >= within.most {
                break;
            }
            if !seen.insert(message) {
                continue;
            }
            let Some(one) = find(db, message, terms)? else { continue };
            let key = if within.each { one.thread_id.to_string() } else { one.message_id.to_string() };
            let held = found.get(&key);
            if held.is_none_or(|held| order(&one) < order(held)) {
                firsts += usize::from(one.score >= best && held.is_none_or(|held| held.score < best));
                found.insert(key, one);
            }
        }
    }
    let mut found = found.into_values().collect::<Vec<_>>();
    order::by_key(&mut found, order);
    Ok(found)
}

/// The best first: by what it is worth, then the last one said.
fn order(found: &Match) -> (Reverse<u64>, Reverse<Time>, api::MessageId) {
    // A thousandth of a point tells apart all that a query can be worth.
    (Reverse((found.score * 1000.0).round() as u64), Reverse(found.message_created_at), found.message_id)
}

impl Reach {
    /// The most that a message can be worth which was not found before this: [`grade`].
    fn best(self, terms: usize) -> f64 {
        let (together, least) = match self {
            Self::Whole => (200.0, 3),
            Self::Starts => (100.0, 2),
            Self::Inside => (100.0, 1),
        };
        (if terms > 1 { together } else { 0.0 }) + (3 * (terms - 1) + least) as f64 / terms as f64
    }

    /// What the index is asked, for each term. Its words are letters and digits, so they need no care but their quotes.
    fn ask(self, db: &Db, terms: &[Term]) -> Result<Vec<String>> {
        let is_open = |term: &Term| !term.exact && is_open(&term.words[0]);
        let is_inside =
            |term: &Term| matches!(self, Self::Inside) && is_open(term) && term.words[0].chars().count() >= INSIDE;
        let letters = terms.iter().filter(|term| is_inside(term)).map(|term| &*term.words[0]).collect::<Vec<_>>();
        let mut holding = holding(db, &letters)?.into_iter();
        let ask = |term: &Term| match self {
            Self::Starts | Self::Inside if is_open(term) => {
                let others = if is_inside(term) { holding.next().unwrap_or_default() } else { vec![] };
                begins(&term.words[0], &others)
            }
            _ => term.words.iter().map(|word| either(&spellings(word), "")).collect::<Vec<_>>().join(" AND "),
        };
        Ok(terms.iter().map(ask).collect())
    }
}

/// Asks the index for what begins with these letters, or is one of the `others`.
fn begins(letters: &str, others: &[String]) -> String {
    let mut starts = spellings(letters);
    // The letter that is not typed yet may make one of both: `co` begins `c\u{153}ur`.
    for (one, two) in LIGATURES {
        if let Some(before) = two.get(..1).and_then(|first| letters.strip_suffix(first)) {
            starts.push(format!("{before}{one}"));
        }
    }
    let begins = either(&starts, "*");
    if others.is_empty() { begins } else { format!("({begins} OR {})", either(others, "")) }
}

fn either(words: &[String], after: &str) -> String {
    let words = words.iter().map(|word| format!("\"{word}\"{after}")).collect::<Vec<_>>();
    if words.len() == 1 { words.concat() } else { format!("({})", words.join(" OR ")) }
}

/// The texts of each conversation that have these letters, the last first, for an agent that looks for `v0.3` or for the
/// middle of a name. The words of it are [side by side](place) there.
pub fn said(db: &Db, letters: &str) -> Result<HashMap<ThreadId, Vec<i64>>> {
    let pieces = words(letters).map(|word| plain(word.text).collect::<String>()).collect::<Vec<_>>();
    let long = pieces.iter().filter(|piece| piece.chars().count() >= INSIDE).map(|piece| &**piece).collect::<Vec<_>>();
    let holding = holding(db, &long)?;
    let mut asked = long.iter().zip(&holding).map(|(piece, others)| begins(piece, others)).collect::<Vec<_>>();
    if asked.is_empty() {
        asked.extend(pieces.iter().map(|piece| begins(piece, &[])));
    }
    if asked.is_empty() {
        return Ok(HashMap::new());
    }
    // One word has them wherever the index has it. Of several, only the text says whether they are side by side.
    let sql = "SELECT messages.thread, parts.seq, iif(?2, NULL, coalesce(parts.head ->> 'displayText', parts.head ->> 'text'))
                 FROM words JOIN parts ON parts.seq = words.rowid
                 JOIN messages ON messages.seq = parts.message
               WHERE words MATCH ?1 AND parts.head LIKE '{\"type\":\"text\"%' AND messages.data ->> 'role' <> 'system'
               ORDER BY words.rowid DESC";
    let has = |text: Option<String>| text.is_none_or(|text| place(&text, letters).is_some());
    let given = (asked.join(" AND "), pieces.len() == 1);
    let mut said = HashMap::<_, Vec<_>>::new();
    for found in db.all(sql, given, |row| Ok(has(row.get(2)?).then_some((row.get(0)?, row.get(1)?))))? {
        let Some((thread, part)) = found else { continue };
        said.entry(thread).or_default().push(part);
    }
    Ok(said)
}

/// For each of some letters, the words of the journal that have them after their start, those said most first. All are
/// looked for at once: the index counts every place of every word for it. What is only the letters of a hash is left out.
fn holding(db: &Db, letters: &[&str]) -> Result<Vec<Vec<String>>> {
    if letters.is_empty() {
        return Ok(vec![]);
    }
    let mut found = vec![Vec::<(i64, String)>::new(); letters.len()];
    let letters = letters.iter().map(|letters| spellings(letters)).collect::<Vec<_>>();
    let is_hash = |word: &str| word.len() >= 8 && word.bytes().all(|byte| matches!(byte, b'a'..=b'f' | b'0'..=b'9'));
    db.all("SELECT term, doc FROM vocabulary", [], |row| {
        let word = row.get_ref(0)?.as_str()?;
        for (letters, found) in letters.iter().zip(&mut found) {
            let has = |letters: &String| word.contains(letters) && !word.starts_with(letters);
            if letters.iter().any(has) && !is_hash(word) {
                found.push((row.get::<_, i64>(1)?, word.to_string()));
            }
        }
        Ok(())
    })?;
    let most_said = |mut words: Vec<(i64, String)>| {
        order::by_key(&mut words, |(count, _)| Reverse(*count));
        words.into_iter().take(HOLDING).map(|(_, word)| word).collect()
    };
    Ok(found.into_iter().map(most_said).collect())
}

/// The messages that have every term, in one of their parts or in several, the last one said first.
fn places(db: &Db, asked: &[String], within: &Within) -> Result<Vec<i64>> {
    let asked = if asked.len() > APART { vec![asked.join(" AND ")] } else { asked.to_vec() };
    if asked.len() > 1 || !within.given.is_empty() {
        return Ok(places_of(db, &asked, within, None)?.0);
    }
    // What was said last may all be in conversations that are not looked in.
    let (places, hide_others) = places_of(db, &asked, within, Some(HELD))?;
    Ok(if hide_others { places_of(db, &asked, within, Some(PASSED))?.0 } else { places })
}

/// These places, from so many of the last ones that have a term, and whether too few are where one looks.
fn places_of(db: &Db, asked: &[String], within: &Within, most: Option<usize>) -> Result<(Vec<i64>, bool)> {
    // The index alone says which parts have a term. No other table is opened but for those of the rarest one.
    let limit = most.map_or(-1, |most| most as i64);
    let has = "SELECT rowid FROM words WHERE words MATCH ?1 ORDER BY rowid DESC LIMIT ?2";
    let has = asked.iter().map(|term| db.all(has, (term, limit), |row| row.get::<_, i64>(0)));
    let mut has = has.collect::<Result<Vec<_>>>()?;
    if !within.given.is_empty() {
        // Few conversations are given by name, and what all the others say is not to hide what they do.
        let own = format!(
            "SELECT parts.seq FROM messages JOIN parts ON parts.message = messages.seq
             WHERE messages.thread IN (SELECT id FROM threads WHERE {})",
            within.threads
        );
        let own = db.all(&own, [within.given], |row| row.get::<_, i64>(0))?.into_iter().collect::<HashSet<_>>();
        has.iter_mut().for_each(|has| has.retain(|part| own.contains(part)));
    }
    order::by_key(&mut has, Vec::len);
    let Some((rarest, others)) = has.split_first() else { return Ok((vec![], false)) };

    let may = format!(
        "SELECT 1 FROM threads WHERE id = ?2 AND {}
            AND NOT private",
        within.threads
    );
    let (mut once, mut turns) = (HashSet::new(), HashMap::<ThreadId, Option<usize>>::new());
    let (mut places, mut threads) = (vec![], 0);
    for part in rarest {
        let Some((message, thread, at)) = said_in(db, *part)?.filter(|(message, ..)| once.insert(*message)) else {
            continue;
        };
        let turn = match turns.entry(thread) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(new) => new.insert(db.one::<i64>(&may, (within.given, thread))?.map(|_| 0)),
        };
        let Some(turn) = turn else { continue };
        let has_all = |parts: &[i64]| {
            let in_one =
                |has: &Vec<i64>| parts.iter().any(|part| has.binary_search_by(|other| part.cmp(other)).is_ok());
            others.iter().all(in_one)
        };
        // Nearly always one part says it all.
        if !has_all(&[*part])
            && !has_all(&db.all("SELECT seq FROM parts WHERE message = ?1", [message], |row| row.get(0))?)
        {
            continue;
        }
        *turn += 1;
        places.push((*turn, at, message));
        threads += usize::from(*turn == 1);
        if threads == READ || places.len() == HELD {
            break;
        }
    }
    order::by_key(&mut places, |(turn, ..)| *turn);
    places.truncate(READ);
    // A conversation that came from elsewhere is behind others that are older.
    order::by_key(&mut places, |(_, at, _)| Reverse(*at));
    let is_cut = most == Some(rarest.len());
    Ok((places.into_iter().map(|(.., message)| message).collect(), is_cut && threads < within.most))
}

/// The message of a part, its conversation and when it was said. What the core says is not searched.
fn said_in(db: &Db, part: i64) -> Result<Option<(i64, ThreadId, Time)>> {
    let sql = "SELECT message, thread, data ->> 'createdAt' FROM parts JOIN messages ON messages.seq = message
               WHERE parts.seq = ?1 AND data ->> 'role' <> 'system'";
    Ok(db.all(sql, [part], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?.pop())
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

/// Two letters written as one, which a keyboard types as two. They are no accent, so the index keeps them as they are.
const LIGATURES: [(char, &str); 2] = [('\u{153}', "oe"), ('\u{e6}', "ae")];

/// A text without its accents, capitals and ligatures.
pub fn plain(text: &str) -> impl Iterator<Item = char> {
    let letters = text.nfd().filter(|char| !is_combining_mark(*char)).flat_map(char::to_lowercase);
    letters.flat_map(|char| {
        let two = LIGATURES.iter().find(|(one, _)| *one == char).map(|(_, two)| *two);
        two.unwrap_or_default().chars().chain(two.is_none().then_some(char))
    })
}

/// A [plain] word as the index may have it: as it is, then with its ligatures.
fn spellings(word: &str) -> Vec<String> {
    let mut all = vec![word.to_string()];
    for (one, two) in LIGATURES {
        if word.contains(two) {
            all.extend(all.clone().iter().map(|word| word.replace(two, &one.to_string())));
        }
    }
    all
}

/// Where a text has some words one after the other, whatever their accents and what stands between them: `cafe-creme` is
/// in `un caf\u{e9} cr\u{e8}me`. In letters of the text.
pub fn place(text: &str, wanted: &str) -> Option<usize> {
    let pieces = words(wanted).map(|word| plain(word.text).collect::<String>()).collect::<Vec<_>>().join(" ");
    let (mut flat, mut starts) = (String::new(), vec![]);
    for word in words(text) {
        if !flat.is_empty() {
            flat.push(' ');
        }
        starts.push((flat.len(), word.start));
        flat.extend(plain(word.text));
    }
    let at = flat.find(&pieces).filter(|_| pieces.chars().count() > 1)?;
    starts.into_iter().take_while(|(from, _)| *from <= at).last().map(|(_, start)| start)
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

    #[test]
    fn nothing_is_opened_that_is_not_shown() {
        let db = Db::empty();
        let run = |sql: &str| drop(db.all(sql, [], |_| Ok(())).unwrap());
        let each = "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 100) INSERT INTO";
        run(&format!("{each} threads (id, data) SELECT printf('thr_%020d', i), '{{}}' FROM n"));
        run(&format!(
            "{each} messages (seq, data) SELECT i, json_object('id', printf('msg_%020d', i), 'threadId',
                printf('thr_%020d', i), 'turnId', 'trn_00000000000000000000', 'role', 'user', 'state', 'complete',
                'createdAt', i) FROM n"
        ));
        run(&format!(
            "{each} parts (seq, message, idx, head) SELECT i, i, 0, json_object('type', 'text', 'text',
                'everywhere ' || iif(i % 50, 'often', 'seldom')) FROM n"
        ));
        let found = |query: &str| {
            let within = Within { threads: "1", given: "", most: 20, each: true };
            matches(&db, &terms(query), within)
                .map(|found| found.iter().map(|found| found.message_created_at.0).collect::<Vec<_>>())
        };
        let last = (81..=100).rev().collect::<Vec<i64>>();
        // Whoever reads one of the others fails.
        run("UPDATE messages SET data = json_set(data, '$.role', 'nobody') WHERE seq <= 80 AND seq <> 50");
        assert_eq!(found("everywhere").unwrap(), last);
        assert_eq!(found("every").unwrap(), last);
        assert_eq!(found("everywhere seldom").unwrap(), [100, 50]);
        assert!(found("often").is_err());
    }

    #[test]
    fn what_others_say_hides_nothing_where_one_looks() {
        let db = Db::empty();
        let run = |sql: &str| drop(db.all(sql, [], |_| Ok(())).unwrap());
        run("INSERT INTO threads (id, data) VALUES ('thr_00000000000000000001', '{\"archived\": false}'),
               ('thr_00000000000000000002', '{\"archived\": true}')");
        run("INSERT INTO messages (seq, data) SELECT value, json_object('id', printf('msg_%020d', value), 'threadId',
               printf('thr_%020d', value), 'turnId', 'trn_00000000000000000000', 'role', 'user', 'state', 'complete',
               'createdAt', value) FROM json_each('[1, 2]')");
        run("INSERT INTO parts (seq, message, idx, head) VALUES (1, 1, 0, '{\"type\":\"text\",\"text\":\"common\"}')");
        run(&format!(
            "WITH RECURSIVE n (i) AS (SELECT 2 UNION ALL SELECT i + 1 FROM n WHERE i < {}) INSERT INTO
               parts (seq, message, idx, head) SELECT i, 2, i, '{{\"type\":\"text\",\"text\":\"common\"}}' FROM n",
            HELD + 2
        ));
        for (threads, given) in
            [("NOT archived", ""), ("id IN (SELECT value FROM json_each(?1))", r#"["thr_00000000000000000001"]"#)]
        {
            let within = Within { threads, given, most: 20, each: true };
            let found = matches(&db, &terms("common"), within).unwrap();
            assert_eq!(found.iter().map(|found| found.message_created_at.0).collect::<Vec<_>>(), [1], "{threads}");
        }
    }
}
