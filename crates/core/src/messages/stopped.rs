//! What a person said in turns that they stopped, told again until one is answered. A stop can reach an agent before it
//! keeps what it was told, even in a session that it has had for long.

use super::{Place, said};
use crate::{
    attachments,
    error::Result,
    moves, origin,
    store::{Db, Tx},
};
use api::{
    ThreadId, TurnId,
    attachments::{LARGEST_TURN, MOST},
    messages::{Attachment, Kind},
};

const BEFORE: &str = "Earlier user messages were interrupted and may be missing from your native session. Keep them as \
    conversation context; the current user request determines what to do next. Do not repeat completed work.\n\n\
    <interrupted-user-messages>\n";
const AFTER: &str = "\n</interrupted-user-messages>\n\nCurrent user request:\n";

/// A prompt and its files, after what was stopped before the message at `seq`, up to the turn that its agent received.
pub fn recall(
    tx: &Tx,
    thread: ThreadId,
    seq: i64,
    prompt: String,
    files: Vec<Attachment>,
    received: Option<TurnId>,
) -> Result<(String, Vec<Attachment>)> {
    let stopped = unanswered(tx, thread, seq, received)?;
    if stopped.is_empty() {
        return Ok((prompt, files));
    }
    // The newest images go with it again, as many as still fit. The agent opens the others where they are.
    let (mut entries, mut images) = (vec![], vec![]);
    let mut slots = MOST.saturating_sub(files.len());
    let mut room = LARGEST_TURN.saturating_sub(files.iter().map(attachments::weight).sum());
    for message in stopped {
        let (text, sent) = said(tx, message)?;
        let mut lines = vec![];
        for (index, file) in sent.into_iter().enumerate().rev() {
            let name = file.name.as_deref().unwrap_or("unnamed");
            let weight = attachments::weight(&file);
            if file.kind == Kind::Image && slots > 0 && weight <= room {
                (slots, room) = (slots - 1, room - weight);
                lines.push(format!("[Image: {name}]"));
                images.push(file);
                continue;
            }
            if file.kind == Kind::Image {
                slots = 0;
            }
            // The first part of a message is its text.
            let path = attachments::path(tx, Place { message, index: index + 1 })?;
            let at = path.map_or_else(String::new, |path| format!(", at {path}"));
            lines.push(format!("[File: {name}{at}]"));
        }
        lines.push(moves::note(tx, message)? + &origin::told(origin::script_of(tx, message)?.as_ref(), text));
        lines.push("[Earlier interrupted user message]".into());
        lines.reverse();
        entries.push(lines.join("\n"));
    }
    entries.reverse();
    images.reverse();
    images.extend(files);
    Ok(([BEFORE, &entries.join("\n\n"), AFTER, &prompt].concat(), images))
}

/// The messages of a person that were stopped since the last turn that an agent went through with, the newest first. What
/// Boite says by itself is none of them, and neither is a command of the agent. An answer can be given in a turn that
/// Boite began, a compaction, which no agent hears before that ends.
fn unanswered(db: &Db, thread: ThreadId, mut seq: i64, received: Option<TurnId>) -> Result<Vec<i64>> {
    // One that took up another turn was told all of it again.
    let sql = "SELECT messages.seq, status, turns.id, turns.data ->> '$.execution.queuedInputInterrupted', messages.data ->> 'role' = 'user' AND head ->> 'activity' IS NULL
                 AND (status = 'stopped' OR turns.data ->> '$.execution.operation' IS NULL) AS own, head ->> 'text'
               FROM messages JOIN turns ON turns.id = turn JOIN parts ON message = messages.seq AND idx = 0
               WHERE messages.thread = ?1 AND messages.seq < ?2 AND (own
                 OR messages.data ->> 'role' = 'system' AND turns.data ->> '$.execution.operation' = 'resume')
               ORDER BY messages.seq DESC LIMIT 1";
    let mut stopped = vec![];
    while let Some((before, status, turn, gave_way, is_own, text)) = db
        .all(sql, (thread, seq), |row| {
            let gave_way = row.get::<_, Option<bool>>(3)?.unwrap_or_default();
            let status = row.get::<_, String>(1)?;
            Ok((row.get(0)?, status, row.get(2)?, gave_way, row.get(4)?, row.get::<_, Option<String>>(5)?))
        })?
        .pop()
    {
        seq = before;
        match &*status {
            _ if is_own && text.is_some_and(|text| is_command(&text)) => {}
            "done" => break,
            // It was told what was stopped before that turn as well.
            "stopped" if is_own && received == Some(turn) => break,
            "stopped" if is_own => stopped.push(seq),
            "error" if is_own && gave_way => stopped.push(seq),
            _ => {}
        }
    }
    Ok(stopped)
}

/// Whether a prompt is a command of the agent, which has to come first: `/name`, and not a path.
pub fn is_command(prompt: &str) -> bool {
    let name = prompt.split_whitespace().next().and_then(|word| word.strip_prefix('/'));
    name.is_some_and(|name| {
        !name.is_empty() && name.chars().all(|letter| letter.is_ascii_alphanumeric() || "_:-".contains(letter))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_no_command() {
        assert!(["/status", " /compact now", "/team:review", "/x\nmore"].map(is_command) == [true; 4]);
        assert!(["/home/me is full", "/", "say /status", "/etc/hosts", ""].map(is_command) == [false; 5]);
    }
}
