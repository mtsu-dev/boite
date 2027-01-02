//! The messages of one conversation that may say something, for a client that has only a page of it. They come with all
//! they say: where the words stand on the screen is for the client to tell, as for the messages that it holds.

use super::{Place, kept, seq, stored};
use crate::{
    error::{Result, refuse},
    search::plain,
    store::View,
};
use api::{
    Json, merge,
    messages::{FindParams, Findings, Head, Part, Tool},
};
use std::collections::HashMap;
use unicode_normalization::char::is_combining_mark;

/// How much an answer weighs before it ends, in bytes, and how many messages are read for one.
const ENOUGH: usize = 256 << 10;
const READ: usize = 4000;
/// How many are read at once.
const STEP: usize = 200;
/// What keeps the place of a part that says nothing to look for.
const NOTHING: &str = r#"{"type":"thinking","text":""}"#;
const OLDER: &str = "SELECT seq, data FROM messages WHERE thread = ?1 AND seq < ?2 ORDER BY seq DESC LIMIT ?3";

pub fn find(view: &View, asked: &FindParams) -> Result<Findings> {
    if asked.query.chars().count() > 200 {
        refuse!("query: expected text up to 200 characters");
    }
    let mut findings = Findings { messages: vec![], offsets: vec![], before: None };
    if asked.query.trim().is_empty() {
        return Ok(findings);
    }
    let thread = asked.thread_id;
    let mut from = asked.before.map_or(Ok(i64::MAX), |id| seq(view, thread, id))?;
    let count = "SELECT count(*) FROM messages WHERE thread = ?1 AND seq < ?2";
    let mut offset = view.one::<i64>(count, (thread, from))?.unwrap_or_default() as usize;
    let (words, running) = (words(&asked.query), view.live.get(thread));
    let (mut weight, mut read) = (0, 0);
    while offset > 0 {
        let rows = view.all(OLDER, (thread, from, STEP as i64), |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))?;
        if rows.is_empty() {
            break;
        }
        for (place, data) in rows {
            (from, offset, read) = (place, offset - 1, read + 1);
            let id = serde_json::from_str::<Head>(&data)?.id;
            let live = running.map(|running| running.parts_of(id).collect()).unwrap_or_default();
            if let Some(parts) = saying(view, place, &live, &words)? {
                let message = merge(&data, &format!(r#"{{"parts":[{}]}}"#, parts.join(",")));
                weight += message.len();
                findings.messages.push(Json::trusted(message));
                findings.offsets.push(offset);
            }
            if weight >= ENOUGH || read >= READ {
                findings.before = Some(id).filter(|_| offset > 0);
                offset = 0;
                break;
            }
        }
    }
    findings.messages.reverse();
    findings.offsets.reverse();
    Ok(findings)
}

/// The words of what is looked for. Others may stand between them in the text, as the address of a link.
fn words(query: &str) -> Vec<String> {
    let pieces = query.split(|char: char| !char.is_alphanumeric() && !is_combining_mark(char));
    pieces.map(bare).filter(|word| !word.is_empty()).collect()
}

/// A text without its accents and capitals, its joined letters apart, a final sigma as any other, and without the marks
/// that may cut a word in two.
fn bare(text: &str) -> String {
    let mut bare = String::with_capacity(text.len());
    for letter in plain(text) {
        match letter {
            '*' | '_' | '~' | '`' | '\\' => {}
            'œ' => bare.push_str("oe"),
            'æ' => bare.push_str("ae"),
            'ς' => bare.push('σ'),
            letter => bare.push(letter),
        }
    }
    bare
}

/// The parts of a message that has all of the words, each at its place.
fn saying(view: &View, message: i64, live: &HashMap<usize, &Part>, words: &[String]) -> Result<Option<Vec<String>>> {
    let (mut parts, mut said) = (vec![], String::new());
    let mut add = |part: Option<(String, String)>| {
        let (part, text) = part.unwrap_or_else(|| (NOTHING.into(), String::new()));
        said.push_str(&bare(&text));
        said.push('\n');
        parts.push(part);
    };
    let stored = stored(view, message)?;
    for (index, (copy, is_light)) in stored.iter().enumerate() {
        let part = match live.get(&index) {
            Some(part) => Some((*part).clone()),
            None if !may_say(copy) => None,
            None if *is_light => Some(kept(view, Place { message, index })?),
            None => Some(serde_json::from_str(copy)?),
        };
        add(part.map(readable).transpose()?.flatten());
    }
    for index in stored.len().. {
        let Some(part) = live.get(&index) else { break };
        add(readable((*part).clone())?);
    }
    let says = |word: &String| said.contains(word.as_str());
    Ok((parts.iter().any(|part| part != NOTHING) && words.iter().all(says)).then_some(parts))
}

fn may_say(copy: &str) -> bool {
    copy.starts_with(r#"{"type":"text""#)
        || copy.starts_with(r#"{"type":"council""#)
        || copy.starts_with(r#"{"type":"tool""#) && copy.contains(r#""ExitPlanMode""#)
}

/// A part that a page shows the words of, and these words: a text, a plan or the subject of a council.
fn readable(part: Part) -> Result<Option<(String, String)>> {
    let (part, said) = match part {
        Part::Text(text) => {
            let shown = text.more.get("displayText").and_then(|shown| shown.as_str()).unwrap_or(&text.text).to_string();
            (Part::Text(text), shown)
        }
        Part::Council { council_id, topic } => (Part::Council { council_id, topic: topic.clone() }, topic),
        Part::Tool(tool) if tool.name == "ExitPlanMode" => {
            let Some(plan) = tool.input["plan"].as_str().map(String::from) else { return Ok(None) };
            (Part::Tool(Tool { output: None, documents: vec![], ..tool }), plan)
        }
        _ => return Ok(None),
    };
    Ok(Some((serde_json::to_string(&part)?, said)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_accents_and_joined_letters_hide_no_word() {
        assert_eq!(bare("**Al**pha ŒUVRE e\u{301}te\u{301}"), "alpha oeuvre ete");
        assert_eq!(words("l'Été, snake_case ->"), ["l", "ete", "snake", "case"]);
        assert_eq!(bare("Οδός"), bare("ΟΔΌΣ"));
        assert!(words("->").is_empty());
    }
}
