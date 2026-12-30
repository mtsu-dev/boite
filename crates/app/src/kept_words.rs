//! What the core says in its own English, in the language of the window. A refusal has a code beside its sentence. What it
//! keeps, such as why a turn failed, is read by agents too and has none: it is known by its words.
//!
//! `words/core.tsv` holds all of them, one a line: the sentence as the core writes it, with a name for what stands in it, or
//! `#` and its code, then what a person reads, in English and in French.

use crate::words::Words;
use api::Problem;
use serde_json::Value;
use std::{collections::HashMap, sync::LazyLock};

static KNOWN: LazyLock<Known> = LazyLock::new(|| Known::of(include_str!("../words/core.tsv")));

#[derive(Default)]
struct Known {
    codes: HashMap<&'static str, [&'static str; 2]>,
    shapes: Vec<(Shape, [&'static str; 2])>,
}

/// The words of a sentence around what stands in it, each with the name that comes before it.
struct Shape {
    start: &'static str,
    rest: Vec<(&'static str, &'static str)>,
}

type Found<'a> = Vec<(&'static str, &'a str)>;

impl Known {
    fn of(table: &'static str) -> Self {
        let mut known = Self::default();
        for line in table.lines() {
            let mut parts = line.split('\t');
            let (Some(key), Some(english), Some(french)) = (parts.next(), parts.next(), parts.next()) else {
                continue;
            };
            match key.strip_prefix('#') {
                Some(code) => drop(known.codes.insert(code, [english, french])),
                None => known.shapes.push((Shape::of(key), [english, french])),
            }
        }
        known
    }
}

/// The next name in braces: what is before it, the name, and what follows it.
fn name(text: &str) -> Option<(&str, &str, &str)> {
    text.match_indices('{').find_map(|(at, _)| {
        let (name, rest) = text[at + 1..].split_once('}')?;
        let is_name = !name.is_empty() && name.chars().all(|letter| letter.is_alphanumeric() || letter == '_');
        is_name.then_some((&text[..at], name, rest))
    })
}

impl Shape {
    fn of(sentence: &'static str) -> Self {
        let Some((start, mut last, mut left)) = name(sentence) else {
            return Self { start: sentence, rest: Vec::new() };
        };
        let mut rest = Vec::new();
        while let Some((words, next, after)) = name(left) {
            rest.push((last, words));
            (last, left) = (next, after);
        }
        rest.push((last, left));
        Self { start, rest }
    }

    /// What stands in this text, unless it is another one. What is between two names is looked for once, from left to
    /// right, so that a long text of another program costs no more than its length.
    fn stands<'a>(&self, text: &'a str) -> Option<Found<'a>> {
        let mut left = text.strip_prefix(self.start)?;
        let Some(((last, end), middle)) = self.rest.split_last() else {
            return left.is_empty().then(Vec::new);
        };
        left = left.strip_suffix(end)?;
        let mut found = Vec::new();
        for (name, words) in middle {
            // Something stands there, a letter at least.
            let first = left.chars().next()?.len_utf8();
            let to = first + left[first..].find(words)?;
            found.push((*name, &left[..to]));
            left = &left[to + words.len()..];
        }
        found.push((*last, left));
        (!left.is_empty()).then_some(found)
    }
}

/// The names of a sentence with what stands in their place.
fn fill(sentence: &str, what: impl Fn(&str) -> Option<String>) -> String {
    let (mut said, mut left) = (String::new(), sentence);
    while let Some((words, name, rest)) = name(left) {
        said += words;
        said += &what(name).unwrap_or_default();
        left = rest;
    }
    said + left
}

/// One of the sentences that are known. `data` is what the core says beside it.
fn known(french: bool, text: &str, data: Option<&Value>) -> Option<String> {
    KNOWN.shapes.iter().find_map(|(shape, said)| {
        let found = shape.stands(text)?;
        Some(fill(said[usize::from(french)], |name| {
            let there = found.iter().find(|(of, _)| *of == name).map(|(_, words)| kept(french, words));
            there.or_else(|| written(data?.get(name)?))
        }))
    })
}

fn written(value: &Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::String(text) => Some(text.clone()),
        other => Some(other.to_string()),
    }
}

/// A sentence that the core kept, and as it came what another program said after it. Any other words are left as they are.
pub fn kept(french: bool, text: &str) -> String {
    if let Some(whole) = known(french, text, None) {
        return whole;
    }
    // Two sentences at most are its own before the words of another one.
    let ends = text.match_indices(". ").map(|(at, _)| at + 1).filter(|at| *at > 1).take(2);
    let own = ends.into_iter().find_map(|end| Some(known(french, &text[..end], None)? + &text[end..]));
    own.unwrap_or_else(|| text.into())
}

impl Words {
    /// A sentence that the core kept, in this language.
    pub fn kept(&self, text: &str) -> String {
        kept(self.french, text)
    }

    /// The same with the code that the core says beside it, and what it names.
    pub fn said(&self, text: &str, data: Option<&Value>) -> String {
        coded(self.french, data).unwrap_or_else(|| self.kept(text))
    }
}

/// What the code in there says.
fn coded(french: bool, data: Option<&Value>) -> Option<String> {
    let code = |key: &str| KNOWN.codes.get(data?.get(key)?.as_str()?);
    let said = code("says").or_else(|| code("reason"))?;
    Some(fill(said[usize::from(french)], |name| written(data?.get(name)?)).trim().into())
}

/// Why the core refused something.
pub fn refusal(french: bool, problem: &Problem) -> String {
    let data = problem.data.as_ref();
    let coded = coded(french, data).or_else(|| known(french, &problem.message, data));
    coded.unwrap_or_else(|| kept(french, &problem.message))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_code_beside_a_sentence_says_it() {
        let data = json!({ "says": "limits-command", "name": "OpenCode Go", "command": "opencode2 auth login" });
        let words = Words::of("fr-FR");
        let said = "OpenCode Go n'est pas connecté à un abonnement. Lancez opencode2 auth login, puis actualisez.";
        assert_eq!(words.said("Connect OpenCode Go.", Some(&data)), said);
        assert_eq!(words.said("Connect OpenCode Go.", None), "Connect OpenCode Go.");
    }

    #[test]
    fn a_kept_sentence_is_said_with_what_stands_in_it() {
        let signed_out = "Claude is signed out. Sign in again, then resume this conversation.";
        assert_eq!(kept(false, signed_out), signed_out);
        assert_eq!(
            kept(true, signed_out),
            "Claude est déconnecté. Reconnectez-vous, puis reprenez cette conversation."
        );
        assert_eq!(
            kept(true, "/home/me/a.toml is missing. Reinstall boite-a."),
            "/home/me/a.toml n'est plus là. Réinstallez boite-a."
        );
        assert_eq!(
            kept(true, "Claude is overloaded and refused the request. API Error: 529. Try later."),
            "Claude est surchargé et a refusé la demande. API Error: 529. Try later.",
            "another program said the end"
        );
        for own in ["", "There is no active session.", "The model is overloaded.\nTry again.", "{", "{name} {"] {
            assert_eq!(kept(true, own), own);
        }
        let trace = "at step 4 of run (4.js), and more is on its way, with 3 retries\n".repeat(4000);
        assert_eq!(kept(true, &trace), trace);
    }

    #[test]
    fn a_refusal_is_said_by_its_code() {
        let refused = |message: &str, data| Problem { code: 0, message: message.into(), data: Some(data) };
        let unknown = refused("no", json!({ "says": "aside-unknown", "name": "Pi" }));
        assert_eq!(refusal(false, &unknown), "Pi does not answer side questions.");
        let signed_out = refused("the account a@b.c is not logged in", json!({ "providerName": "Claude" }));
        assert!(refusal(true, &signed_out).starts_with("Claude n'est pas connecté sur cette machine."));
        let new = refused("something newer", json!({ "says": "a code of tomorrow" }));
        assert_eq!(refusal(true, &new), "something newer");
    }

    #[test]
    fn every_line_of_the_table_is_whole() {
        for line in include_str!("../words/core.tsv").lines() {
            let parts: Vec<_> = line.split('\t').collect();
            assert!(parts.len() == 3 && parts.iter().all(|part| !part.is_empty()), "{line}");
        }
    }
}
