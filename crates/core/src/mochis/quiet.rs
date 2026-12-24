//! Whether a mochi that began a turn by itself has something to say.
//!
//! It ends a turn that found nothing with one [line](is_line), and nobody hears of it. That line takes back nothing: what
//! failed, asked or was found on the way reaches its person whatever it says.

use super::{open, words::start};
use crate::{
    error::Result,
    messages,
    store::{Db, Document, Tx},
};
use api::{
    ThreadId, Time, TurnId,
    messages::{MessageState, Part, Role, Text, ToolStatus},
    turns::Turn,
};
use serde::{Deserialize, Serialize};
use std::path::Path;

const QUIET: &str = "[quiet]";
/// The line that carries something it found unasked.
const SPOTTED: &str = "[spotted]";

/// What a routine is told while its person has yet to answer the last find of the day.
pub const HELD: &str = "Boite: you sent a [spotted] finding today and the user has not answered it yet: send no other today. Keep what you find for later, or for your morning brief.";

/// Whether something said is that one line: the mark, and a few words on what was looked at.
pub fn is_line(said: &str) -> bool {
    let said = said.trim().to_lowercase();
    let why = said.strip_prefix(QUIET).filter(|why| why.starts_with([' ', '\t'])).map(str::trim);
    why.is_some_and(|why| !why.is_empty() && !why.contains('\n') && !why.contains(QUIET) && !why.contains(SPOTTED))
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
    let said = messages::texts(db, turn)?;
    Ok(match &said[..] {
        [] => Said::Nothing,
        [only] if is_line(only) => Said::Quiet,
        said if said.iter().any(|text| text.to_lowercase().contains(QUIET)) => Said::Alert,
        _ => Said::News,
    })
}

/// Whether anything in a turn failed, asked or was found, whatever its answer says.
pub fn alerts(db: &Db, turn: TurnId) -> Result<bool> {
    let all = db.all("SELECT seq FROM messages WHERE turn = ?1 ORDER BY seq", [turn], |row| row.get::<_, i64>(0))?;
    for message in all {
        let head = messages::head(db, message)?;
        if head.state == MessageState::Error {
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
        Part::Tool(tool) => {
            tool.status != ToolStatus::Done || tool.exit_code.is_some_and(|code| code != 0) || tool.user_run.is_some()
        }
        Part::Thinking(_) | Part::Compaction { .. } => false,
        _ => true,
    }
}

/// What a mochi waited for as it began a turn by itself. What it adds meanwhile is news to its person.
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
    fn a_quiet_line_says_what_was_looked_at_and_nothing_else() {
        for (said, expected) in [
            ("[quiet] the tray", true),
            (" [Quiet]\tthe tray \n", true),
            ("[quiet]", false),
            ("[quiet]the tray", false),
            ("[quiet] the tray\nIt is empty.", false),
            ("[quiet] [spotted] an empty tray", false),
            ("Nothing. [quiet] the tray", false),
        ] {
            assert_eq!(is_line(said), expected, "{said:?}");
        }
    }

    #[test]
    fn what_failed_or_asks_is_not_kept_quiet() {
        let tool = |more: serde_json::Value| {
            let mut tool =
                json!({ "type": "tool", "toolId": "t", "name": "Bash", "input": {}, "output": null, "status": "done" });
            tool.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            tool
        };
        for (part, expected) in [
            (tool(json!({})), false),
            (tool(json!({ "exitCode": 0 })), false),
            (tool(json!({ "exitCode": 1 })), true),
            (tool(json!({ "status": "error" })), true),
            (tool(json!({ "status": "running" })), true),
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
