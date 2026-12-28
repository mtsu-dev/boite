//! What a persistent agent writes when a turn that it began by itself has nothing for its person: one short line behind a
//! mark. The core reads it to tell nobody of that turn, and the window to fold it.

use super::{Operation, Turn};
use crate::messages::{Part, Text};
use std::borrow::Cow;

const QUIET: &str = "[quiet]";
/// From this length on, what it wrote is something to read.
const MESSAGE: usize = 400;
/// The line that carries something it found unasked.
pub const SPOTTED: &str = "[spotted]";
/// What Markdown can put around the mark.
const WRAPS: [&str; 6] = ["**", "__", "`", "*", "_", ""];

/// Whether an answer says that there is nothing for its person: it is one short line behind the mark. A report that ends
/// on the mark, or that goes on under it, is still a report.
pub fn is_marked(said: &str) -> bool {
    reason(said).is_some()
}

/// What such an answer says was looked at. It is empty when the mark is all there is.
pub fn reason(said: &str) -> Option<&str> {
    let line = said.trim();
    if line.contains('\n') || is_long(line) || has_find(line) {
        return None;
    }
    let after = after_mark(line.trim_start_matches([' ', '\t', '>', '*', '_', '`']))?;
    let words = after.trim_start_matches(['*', '_', '`']).trim_start_matches([' ', '\t', ':']);
    Some(words.trim_end_matches(|letter: char| letter.is_whitespace() || ":*_`".contains(letter)))
}

fn after_mark(words: &str) -> Option<&str> {
    let (mark, after) = words.split_at_checked(QUIET.len())?;
    mark.eq_ignore_ascii_case(QUIET).then_some(after)
}

fn is_long(said: &str) -> bool {
    said.encode_utf16().count() >= MESSAGE
}

/// Whether a text carries something the agent found unasked.
pub fn has_find(said: &str) -> bool {
    said.as_bytes().windows(SPOTTED.len()).any(|letters| letters.eq_ignore_ascii_case(SPOTTED.as_bytes()))
}

/// Whether what an agent wrote before its last words is a message of its own, and not a word on its next step: it is
/// long, it lays something out, or it says what was found. `isMessageOnTheWay` of the contracts reads the same.
pub fn is_message(said: &str) -> bool {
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
    is_long(said) || has_find(said) || said.lines().any(is_laid_out)
}

/// Whether nobody asked for a turn of a mochi: it was a moment, some news, or the words of another agent. One that goes
/// on with a turn that was cut can owe its person an answer.
pub fn is_its_own(turn: &Turn) -> bool {
    use Operation::*;
    matches!(turn.execution.operation, Some(Routine | Event | Coordination | Delegation | PullRequest | Background))
}

/// Whether a part of such a turn is for its person, whatever the answer says: it asks, it shows, it failed, or they did it.
/// A step that failed is one that the agent got past. `is_own` parts are of the agent.
pub fn is_alert(part: &Part, is_own: bool) -> bool {
    match part {
        Part::Text(Text { text, more, .. }) => {
            let is_true = |name: &str| more.get(name).is_some_and(|value| value == true);
            let has_failed = more.get("proofSource").is_some_and(|proof| proof["status"] == "error");
            is_true("backgroundLost") || has_failed || is_own && has_find(text)
        }
        Part::Tool(tool) => tool.user_run.is_some(),
        Part::Thinking(_) | Part::Compaction { .. } => false,
        _ => true,
    }
}

/// An answer as its person reads it: the mark is for the core. It can open the answer, or its last line. An answer that is
/// the mark alone stays, for something to be read.
pub fn unmarked(said: &str) -> Cow<'_, str> {
    let is_there = has_mark(said);
    let opened = if is_there { bare(said.trim_start()).unwrap_or(said) } else { said };
    let end = opened.trim_end().rfind('\n').filter(|_| is_there);
    let signed = end.and_then(|end| {
        let line = opened[end + 1..].trim_start_matches([' ', '\t']);
        Some((&opened[..opened.len() - line.len()], bare(line)?))
    });
    let read = signed.map_or(Cow::Borrowed(opened), |(before, after)| format!("{before}{after}").into());
    if read.trim().is_empty() { said.into() } else { read }
}

fn has_mark(said: &str) -> bool {
    said.as_bytes().windows(QUIET.len()).any(|letters| letters.eq_ignore_ascii_case(QUIET.as_bytes()))
}

/// What follows the mark that opens a line.
fn bare(line: &str) -> Option<&str> {
    let unwrapped = |wrap: &&str| after_mark(line.strip_prefix(wrap)?)?.strip_prefix(wrap);
    Some(WRAPS.iter().find_map(unwrapped)?.trim_start_matches([' ', '\t', ':']))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_answer_is_quiet_when_it_is_one_short_line_behind_the_mark() {
        let long = format!("[quiet] {}", "\u{e9}".repeat(MESSAGE));
        for (said, expected) in [
            (long.as_str(), None),
            ("[quiet] the tray", Some("the tray")),
            (" [Quiet]\tthe tray \n", Some("the tray")),
            ("[quiet]", Some("")),
            ("[quiet]: the tray:", Some("the tray")),
            ("`[quiet] the tray`", Some("the tray")),
            ("**[quiet]** the tray", Some("the tray")),
            ("[quiet] 2 trays:\n- The blue one is empty.\n- The red one is new.", None),
            ("\n\n[quiet] the tray", Some("the tray")),
            ("The tray is empty.\n\n[quiet] the tray", None),
            ("[quiet] the tray\n**The printer is on fire.**", None),
            ("[quiet] [Spotted] an empty tray", None),
            ("I end with [quiet] when the tray is empty.", None),
            ("The tray is full.", None),
            ("\u{e9}\u{e9}\u{e9}\u{e9}", None),
        ] {
            assert_eq!(reason(said), expected, "{said:?}");
            assert_eq!(is_marked(said), expected.is_some(), "{said:?}");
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
            ("[spotted] a tray at half its price", true),
            ("#12 and 3.5 are trays, -4 is not.", false),
        ] {
            assert_eq!(is_message(said), expected, "{said:?}");
        }
    }

    #[test]
    fn the_mark_is_not_read_and_the_words_after_it_are() {
        for (said, read) in [
            ("[quiet] the tray", "the tray"),
            ("The tray is full.\n\n[quiet] the tray", "The tray is full.\n\nthe tray"),
            ("The tray is full.\n  **[Quiet]**: the tray\n", "The tray is full.\n  the tray\n"),
            ("`[quiet]` marks an empty tray", "marks an empty tray"),
            ("*[quiet]* the tray", "the tray"),
            ("_[quiet]_: the tray", "the tray"),
            ("[quiet]", "[quiet]"),
            ("[quiet] one\ntwo", "one\ntwo"),
            // Only the last line signs off, and only at its start.
            ("One\n[quiet] two\nthree", "One\n[quiet] two\nthree"),
            ("I end with [quiet] then.", "I end with [quiet] then."),
        ] {
            assert_eq!(unmarked(said), read, "{said:?}");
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
                json!({ "type": "question", "questionId": crate::QuestionId::new(), "text": "Which tray?", "options": [], "allowText": true, "multiple": false }),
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
