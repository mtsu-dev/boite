//! A person's own words. A pass over the memory of their mochi may write that they agreed to something, or prefer it,
//! only by quoting them, and the quotes are looked for in what it read: a "yes" that answered something else is no
//! agreement.

use super::{
    schedule,
    words::{end, joined, line, start},
};
use crate::{error::Result, store::Db};
use api::Time;
use rusqlite::{Params, Row};
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

/// Something said in the conversation of a mochi, as a pass reads it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Said {
    pub by_user: bool,
    /// Neither the person nor their mochi said it.
    #[serde(default)]
    pub by_script: bool,
    pub at: Time,
    pub text: String,
}

impl Said {
    pub fn by_mochi(&self) -> bool {
        !self.by_user && !self.by_script
    }
}

pub const BY_SCRIPT: &str = "[Not the user: a script sent it] ";

/// The characters a pass reads of all that was said.
pub const READ: usize = 40_000;

/// What a person and their mochi said to each other, the oldest first: so many characters of a message of the person,
/// and of an answer, in the last `most` of them. What the core wrote is not of it.
pub fn said(
    db: &Db,
    which: &str,
    params: impl Params,
    (asked, answered): (usize, usize),
    most: usize,
) -> Result<Vec<Said>> {
    let sql = format!(
        "SELECT messages.data ->> 'role' = 'user', max(head ->> '$.sentFrom.client' = 'script'), messages.data ->> 'createdAt', group_concat(head ->> 'text', char(10) ORDER BY idx) AS said
         FROM messages JOIN parts ON message = messages.seq JOIN turns ON turns.id = turn
         WHERE messages.data ->> 'role' IN ('user', 'assistant') AND head ->> 'type' = 'text' AND {which}
         GROUP BY message HAVING trim(said, char(9, 10, 13, 32)) <> '' ORDER BY message DESC LIMIT {most}"
    );
    let read = |row: &Row| {
        let (is_script, text) = (row.get::<_, Option<bool>>(1)? == Some(true), row.get::<_, String>(3)?);
        let is_asked = row.get::<_, bool>(0)?;
        // The end of an answer holds what it proposes, and the start of a message what it asks.
        let text = if is_asked { start(&text, asked) } else { end(&text, answered) };
        let text = if is_script { format!("{BY_SCRIPT}{text}") } else { text };
        Ok(Said { by_user: is_asked && !is_script, by_script: is_script, at: row.get(2)?, text })
    };
    let mut said = db.all(&sql, params, read)?;
    said.reverse();
    Ok(said)
}

/// As much of what was said last as a pass reads.
pub fn latest(mut said: Vec<Said>) -> Vec<Said> {
    let mut long = 0;
    let fits = |one: &&Said| {
        long += one.text.chars().count();
        long <= READ
    };
    let kept = said.iter().rev().take_while(fits).count();
    said.split_off(said.len() - kept)
}

/// How many of the first of them fit in so many `characters`. An answer goes with the words that reply to it: a "yes" is
/// read right after what it answers.
pub fn first(said: &[Said], characters: usize) -> usize {
    let mut long = 0;
    let fits = |one: &&Said| {
        long += one.text.chars().count();
        long <= characters
    };
    let mut kept = said.iter().take_while(fits).count().max(1);
    while kept > 1 && said.get(kept).is_some_and(|next| next.by_user) {
        kept -= 1;
    }
    // The rest is found by its time: what was said at the same one stays together.
    while said.get(kept).is_some_and(|next| next.at <= said[kept - 1].at) {
        kept += 1;
    }
    kept
}

pub fn rule(name: &str) -> String {
    format!(
        "The user's own words: write that the user agreed to, approved, validated or chose something only as: user said \"<their exact words>\" (YYYY-MM-DD) to \"<the proposal, quoted from {name}'s message their words answered>\". A reply such as \"yes, go ahead\" covers only what the message right before it proposed; when it could answer several things, or the proposal came earlier, write instead that it waits for their answer. A preference or a refusal takes the same form without \"to\": their words, not what you infer from them, and a one-off choice is no preference. Boite checks every quote against the conversation: an agreement it cannot find there becomes \"waits for the user's answer\", any other line with a quote it cannot find is left out."
    )
}

/// Checks what a pass writes against what it read, and counts what it had wrong.
pub struct Checked<'a> {
    said: &'a [Said],
    waiting: usize,
    dropped: usize,
    pub skipped: usize,
}

struct Quote<'a> {
    from: usize,
    to: usize,
    words: &'a str,
    day: &'a str,
    proposal: Option<&'a str>,
}

impl<'a> Checked<'a> {
    pub fn against(said: &'a [Said]) -> Self {
        Self { said, waiting: 0, dropped: 0, skipped: 0 }
    }

    /// A text without the words that nobody said. A line that was there `before` is not asked again.
    pub fn text(&mut self, text: &str, before: &str) -> String {
        let mut lines = vec![];
        for line in text.split('\n') {
            let quotes = if before.lines().any(|known| known.trim() == line.trim()) { vec![] } else { quotes(line) };
            let wrong: Vec<_> = quotes.iter().filter(|quote| !self.is_true(quote)).collect();
            if wrong.iter().any(|quote| quote.proposal.is_none()) {
                self.dropped += 1;
                continue;
            }
            self.waiting += usize::from(!wrong.is_empty());
            let mut line = line.to_string();
            for quote in wrong.iter().rev() {
                let waits = format!("waits for the user's answer to \"{}\"", quote.proposal.unwrap_or_default().trim());
                line.replace_range(quote.from..quote.to, &waits);
            }
            lines.push(line);
        }
        lines.join("\n")
    }

    /// Whether a text quotes what they did say, which settles what waited for them.
    pub fn settles(&self, text: &str) -> bool {
        quotes(text).iter().any(|quote| self.is_true(quote))
    }

    /// Their words, on that day, and right after the mochi proposed that.
    fn is_true(&self, quote: &Quote) -> bool {
        self.said.iter().enumerate().any(|(index, one)| {
            // A pass may count the day here or in UTC.
            let is_day = one.at.iso().starts_with(quote.day) || schedule::day_of(one.at) == quote.day;
            let asked = || self.said[..index].iter().rfind(|before| before.by_mochi());
            let is_answer = |proposal| asked().is_some_and(|before| holds(&before.text, proposal));
            one.by_user && is_day && holds(&one.text, quote.words) && quote.proposal.is_none_or(is_answer)
        })
    }

    pub fn note(&self) -> Option<String> {
        let part = |count: usize, one: &str, rest: &str| {
            let s = if count == 1 { "" } else { "s" };
            (count > 0).then(|| format!("{count} {one}{s} {rest}"))
        };
        let parts = [
            part(self.waiting, "agreement", "not found in the conversation, left waiting for the user's answer"),
            part(self.dropped, "line", "quoting words the user did not say left out"),
            part(self.skipped, "open change", "skipped"),
        ];
        let parts = joined(parts, "; ");
        (!parts.is_empty()).then(|| format!("Boite: {parts}."))
    }
}

/// The quotes of a person in a line: `user said "<words>" (<day>)`, and `to "<proposal>"`.
fn quotes(line: &str) -> Vec<Quote<'_>> {
    const START: &str = "user said";
    let lower = line.to_ascii_lowercase();
    let read = |(from, _): (usize, &str)| {
        let (words, rest) = quoted(&line[from + START.len()..])?;
        let (day, rest) = rest.trim_start().strip_prefix('(')?.split_once(')')?;
        schedule::start_of(day)?;
        let answers = rest.trim_start().strip_prefix("to").and_then(quoted);
        let (proposal, rest) = answers.map_or((None, rest), |(proposal, rest)| (Some(proposal), rest));
        Some(Quote { from, to: line.len() - rest.len(), words, day, proposal })
    };
    lower.match_indices(START).filter_map(read).collect()
}

fn quoted(text: &str) -> Option<(&str, &str)> {
    let rest = text.trim_start().strip_prefix(['"', '\u{201c}', '\u{ab}'])?;
    rest.split_once(['"', '\u{201d}', '\u{bb}']).filter(|(words, _)| !words.is_empty())
}

/// Letters and digits only: neither the signs nor the case decide.
pub fn plain(text: &str) -> String {
    let letters = text.nfkc().flat_map(char::to_lowercase);
    let words: String = letters.map(|letter| if letter.is_alphanumeric() { letter } else { ' ' }).collect();
    format!(" {} ", line(&words))
}

pub fn holds(text: &str, words: &str) -> bool {
    let words = plain(words);
    !words.trim().is_empty() && plain(text).contains(&words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_person_did_not_say_is_not_written() {
        let one =
            |by_user, text: &str| Said { by_user, by_script: false, at: Time(1_797_892_000_000), text: text.into() };
        let said = [
            one(false, "Shall I order the toner?"),
            one(true, "Yes, go ahead!"),
            one(false, "And the blue mockup?"),
            one(true, "I never print on Mondays."),
            one(false, "Shall I paint the shed?"),
            Said { by_script: true, ..one(false, "Sell the shed") },
            one(true, "Fine by me"),
        ];
        let day = schedule::day_of(said[0].at);
        for (line, expected) in [
            (
                "- user said \"yes, go ahead\" (DAY) to \"order the toner\"",
                Some("- user said \"yes, go ahead\" (DAY) to \"order the toner\""),
            ),
            (
                "- User said \u{201c}yes\u{201d} (DAY) to \u{201c}the blue mockup\u{201d}.",
                Some("- waits for the user's answer to \"the blue mockup\"."),
            ),
            ("- user said \"never print on mondays\" (DAY)", Some("- user said \"never print on mondays\" (DAY)")),
            ("- user said \"never print on mondays\" (2020-01-01)", None),
            (
                "- user said \"fine by me\" (DAY) to \"paint the shed\"",
                Some("- user said \"fine by me\" (DAY) to \"paint the shed\""),
            ),
            (
                "- user said \"fine by me\" (DAY) to \"sell the shed\"",
                Some("- waits for the user's answer to \"sell the shed\""),
            ),
            ("- user said \"I like blue\" (DAY)", None),
            ("- known: user said \"I like red\" (DAY)", Some("- known: user said \"I like red\" (DAY)")),
            ("- the user said nothing", Some("- the user said nothing")),
        ] {
            let (line, expected) = (line.replace("DAY", &day), expected.map(|line| line.replace("DAY", &day)));
            let before = "- known: user said \"I like red\" (DAY)".replace("DAY", &day);
            let mut checked = Checked::against(&said);
            assert_eq!(checked.text(&line, &before), expected.clone().unwrap_or_default(), "{line}");
            assert_eq!(checked.note().is_none(), expected == Some(line));
        }
    }
}
