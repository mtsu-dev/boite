//! Whether a mochi that began a turn by itself has something to say.
//!
//! It ends a turn that found nothing with a [line](is_marked) that says so, and nobody hears of it. Its last words decide:
//! the short sentences on the way were how it worked, and a step that failed is one it got past. What asks its person,
//! what was found for them, a [message](is_message) it wrote on the way and a turn that failed reach them whatever that
//! line says.

use super::{open, words::start};
use crate::{
    error::Result,
    messages,
    store::{Db, Document, Tx},
};
use api::{
    ThreadId, Time, TurnId,
    messages::{MessageState, Part, Role, Text},
    turns::{Operation, Turn, TurnStatus},
};
use serde::{Deserialize, Serialize};
use std::path::Path;

const QUIET: &str = "[quiet]";
/// From this length on, what it wrote is something to read.
const MESSAGE: usize = 400;
/// The line that carries something it found unasked.
const SPOTTED: &str = "[spotted]";

/// What a routine is told while its person has yet to answer the last find of the day.
pub const HELD: &str = "Boite: you sent a [spotted] finding today and the user has not answered it yet: send no other today. Keep what you find for later, or for your morning brief.";

/// Whether an answer says that there is nothing for its person: it is one short line behind the mark. A report that ends
/// on the mark, or that goes on under it, is still a report.
pub fn is_marked(said: &str) -> bool {
    let line = said.trim();
    let words = line.trim_start_matches([' ', '\t', '>', '*', '_', '`']);
    let is_mark = words.get(..QUIET.len()).is_some_and(|mark| mark.eq_ignore_ascii_case(QUIET));
    is_mark && !line.contains('\n') && !is_long(line) && !line.to_lowercase().contains(SPOTTED)
}

fn is_long(said: &str) -> bool {
    said.encode_utf16().count() >= MESSAGE
}

/// Whether what an agent wrote before its last words is a message of its own, and not a word on its next step: it is
/// long, or it lays something out. `isMessageOnTheWay` of the contracts reads the same.
fn is_message(said: &str) -> bool {
    let is_laid_out = |line: &str| {
        let line = line.trim_start_matches([' ', '\t']);
        let title = line.trim_start_matches('#');
        let item = line.strip_prefix(['-', '*', '+']).or_else(|| {
            let after_number = line.trim_start_matches(|letter: char| letter.is_ascii_digit());
            after_number.strip_prefix(['.', ')']).filter(|_| after_number.len() < line.len())
        });
        let is_spaced = |rest: &str| rest.starts_with([' ', '\t']);
        (1..=6).contains(&(line.len() - title.len())) && is_spaced(title)
            || item.is_some_and(is_spaced)
            || [">", "```", "~~~", "|", "!["].iter().any(|mark| line.starts_with(mark))
    };
    is_long(said) || said.lines().any(is_laid_out)
}

/// Whether nobody asked for a turn of a mochi: it was a moment, some news, or the words of another agent. One that goes
/// on with a turn that was cut can owe its person an answer.
pub fn is_its_own(turn: &Turn) -> bool {
    use Operation::*;
    matches!(turn.execution.operation, Some(Routine | Event | Coordination | Delegation | PullRequest | Background))
}

/// What a turn came to.
#[derive(PartialEq)]
pub enum Said {
    Nothing,
    Quiet,
    News,
    /// Something its person has to see.
    Alert,
}

pub fn of(db: &Db, turn: TurnId) -> Result<Said> {
    if alerts(db, turn)? {
        return Ok(Said::Alert);
    }
    let mut said = messages::texts(db, turn)?;
    Ok(match said.pop() {
        None => Said::Nothing,
        Some(last) if is_marked(&last) && !said.iter().any(|said| is_message(said)) => Said::Quiet,
        Some(_) => Said::News,
    })
}

/// Whether the last words of a turn of its own are the [line](is_marked), whatever else is in it.
pub fn says_so(db: &Db, turn: &Turn) -> Result<bool> {
    let is_over = turn.status == TurnStatus::Done && is_its_own(turn);
    Ok(is_over && messages::texts(db, turn.id)?.last().is_some_and(|last| is_marked(last)))
}

/// Whether a turn failed, or anything in it asked, was found or was said by a person, whatever its answer says.
pub fn alerts(db: &Db, turn: TurnId) -> Result<bool> {
    let all = db.all("SELECT seq FROM messages WHERE turn = ?1 ORDER BY seq", [turn], |row| row.get::<_, i64>(0))?;
    for (place, message) in all.into_iter().enumerate() {
        let head = messages::head(db, message)?;
        // The first one is what it was told. A person who wrote after that waits for an answer.
        if head.state == MessageState::Error || place > 0 && head.role == Role::User {
            return Ok(true);
        }
        for part in messages::heads(db, message)? {
            if is_alert(&part.read()?, head.role == Role::Assistant) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn is_alert(part: &Part, is_own: bool) -> bool {
    match part {
        Part::Text(Text { text, more, .. }) => {
            let is_true = |name: &str| more.get(name).is_some_and(|value| value == true);
            let has_failed = more.get("proofSource").is_some_and(|proof| proof["status"] == "error");
            is_true("backgroundLost") || has_failed || is_own && text.to_lowercase().contains(SPOTTED)
        }
        Part::Tool(tool) => tool.user_run.is_some(),
        Part::Thinking(_) | Part::Compaction { .. } => false,
        _ => true,
    }
}

/// What a mochi waited for as its last turn ended, or as it began one by itself. What it adds then is news to its person.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Before {
    waited: Option<Vec<String>>,
    /// It was told of news that its person has yet to read.
    owes: bool,
}

impl Document for Before {
    const NAME: &'static str = "waited";
    type Id = ThreadId;
}

pub fn began(tx: &mut Tx, thread: ThreadId, brain: &Path, owes: bool) -> Result<()> {
    Before { waited: open::waiting(brain).ok(), owes }.put(tx, thread)
}

/// Whether it waits for more than it did, or has news to pass on. One that cannot tell says it does.
pub fn waits_for_more(db: &Db, thread: ThreadId, brain: &Path) -> Result<bool> {
    let Before { waited: Some(before), owes: false } = Before::of(db, thread)? else { return Ok(true) };
    Ok(open::waiting(brain).map_or(true, |now| now.iter().any(|id| !before.contains(id))))
}

/// Its turn is over: what it waits for now is no news in the next one.
pub fn over(tx: &mut Tx, thread: ThreadId, brain: &Path) -> Result<()> {
    began(tx, thread, brain, false)
}

/// When a mochi last sent a find.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Spotted(Option<Time>);

impl Document for Spotted {
    const NAME: &'static str = "spotted";
    type Id = ThreadId;
}

impl Spotted {
    /// One that another Boite sent since is the last one.
    pub fn again(self, tx: &mut Tx, thread: ThreadId) -> Result<()> {
        Self(self.0.max(Self::of(tx, thread)?.0)).put(tx, thread)
    }
}

/// A turn it began by itself is over: a find in it is the one of the day.
pub fn sent(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let is_find = |line: &str| start(line.trim(), SPOTTED.len()).eq_ignore_ascii_case(SPOTTED);
    match messages::answer(tx, turn.id)? {
        Some(said) if said.lines().any(is_find) => Spotted(Some(tx.now)).put(tx, turn.thread_id),
        _ => Ok(()),
    }
}

/// Whether its person has said nothing since the find of today.
pub fn is_unanswered(db: &Db, thread: ThreadId, midnight: Time) -> Result<bool> {
    let Some(at) = Spotted::of(db, thread)?.0.filter(|at| *at >= midnight) else { return Ok(false) };
    let since = "SELECT 1 FROM turns WHERE thread = ?1 AND queued > ?2 AND data ->> '$.execution.operation' IS NULL
        AND coalesce(data ->> '$.execution.automatic', 0) = 0 LIMIT 1";
    Ok(db.one::<i64>(since, (thread, at))?.is_none())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_answer_is_quiet_when_it_is_one_short_line_behind_the_mark() {
        let long = format!("[quiet] {}", "\u{e9}".repeat(MESSAGE));
        for (said, expected) in [
            (long.as_str(), false),
            ("[quiet] the tray", true),
            (" [Quiet]\tthe tray \n", true),
            ("[quiet]", true),
            ("`[quiet] the tray`", true),
            ("**[quiet]** the tray", true),
            ("[quiet] 2 trays:\n- The blue one is empty.\n- The red one is new.", false),
            ("\n\n[quiet] the tray", true),
            ("The tray is empty.\n\n[quiet] the tray", false),
            ("[quiet] the tray\n**The printer is on fire.**", false),
            ("[quiet] [spotted] an empty tray", false),
            ("I end with [quiet] when the tray is empty.", false),
            ("The tray is full.", false),
            ("\u{e9}\u{e9}\u{e9}\u{e9}", false),
        ] {
            assert_eq!(is_marked(said), expected, "{said:?}");
        }
    }

    #[test]
    fn a_long_text_or_one_laid_out_is_a_message_and_a_word_on_the_next_step_is_not() {
        let long = "\u{e9}".repeat(MESSAGE);
        for (said, expected) in [
            (long.as_str(), true),
            (&long[2..], false),
            ("I look at the trays.", false),
            ("Three pictures:\n\n![The blue tray](blue.png)", true),
            ("## Trays", true),
            ("Two trays:\n  1. The blue one", true),
            ("- The blue one", true),
            ("> Empty the tray", true),
            ("| Tray | Leaves |", true),
            ("#12 and 3.5 are trays, -4 is not.", false),
        ] {
            assert_eq!(is_message(said), expected, "{said:?}");
        }
    }

    #[test]
    fn what_asks_or_was_found_is_not_kept_quiet_and_a_step_that_failed_is() {
        let tool = |more: serde_json::Value| {
            let mut tool =
                json!({ "type": "tool", "toolId": "t", "name": "Bash", "input": {}, "output": null, "status": "done" });
            tool.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            tool
        };
        for (part, expected) in [
            (tool(json!({})), false),
            (tool(json!({ "exitCode": 0 })), false),
            (tool(json!({ "exitCode": 1 })), false),
            (tool(json!({ "status": "error" })), false),
            (
                json!({ "type": "question", "questionId": api::QuestionId::new(), "text": "Which tray?", "options": [], "allowText": true, "multiple": false }),
                true,
            ),
            (json!({ "type": "text", "text": "[quiet] the tray" }), false),
            (json!({ "type": "text", "text": "A [Spotted] leaf" }), true),
            (json!({ "type": "text", "text": "", "backgroundLost": true }), true),
            (json!({ "type": "thinking", "text": "Hm." }), false),
            (json!({ "type": "error", "message": "No paper." }), true),
        ] {
            assert_eq!(is_alert(&serde_json::from_value(part.clone()).unwrap(), true), expected, "{part}");
        }
    }
}
