//! Messages that change conversation: cut by a rewind, copied by a fork, gone with the conversation they were in.

use super::came_late;
use crate::{attachments, error::Result, store::Tx};
use api::{
    MessageId, ThreadId, TurnId,
    messages::{Head, MessageState},
    turns::{Turn, TurnStatus},
};
use std::collections::HashMap;

/// How much of what was said leaves in one change: so many messages, and what the last of them brings past so many bytes.
const MESSAGES: i64 = 100;
const BYTES: i64 = 1 << 20;

/// Gives another conversation the messages of one from `seq` on, and the turns that start there.
pub fn move_from(tx: &mut Tx, from: ThreadId, seq: i64, to: ThreadId) -> Result<()> {
    let starts = "UPDATE turns SET data = json_set(data, '$.threadId', ?3)
                  WHERE thread = ?1 AND NOT EXISTS (SELECT 1 FROM messages WHERE turn = turns.id AND seq < ?2)";
    tx.execute(starts, (from, seq, to))?;
    let said = "UPDATE messages SET data = json_set(data, '$.threadId', ?3) WHERE thread = ?1 AND seq >= ?2";
    tx.execute(said, (from, seq, to)).map(drop)
}

/// Gives a new message its place, after all that is there. Never one below zero, though nothing else may be there yet:
/// what an older Boite had is still to take those.
pub fn place(tx: &mut Tx, head: &Head) -> Result<i64> {
    let sql = "INSERT INTO messages (seq, data) VALUES ((SELECT max(0, coalesce(max(seq), 0)) + 1 FROM messages), ?1)";
    tx.insert(sql, [serde_json::to_string(head)?])
}

pub fn remove_all(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    while remove_some(tx, thread)? {}
    tx.execute("DELETE FROM turns WHERE thread = ?1", [thread]).map(drop)
}

/// Takes out the first messages of a conversation, as many as a change can that others wait for. Says whether there
/// were any.
pub fn remove_some(tx: &mut Tx, thread: ThreadId) -> Result<bool> {
    remove_first(tx, thread, i64::MAX)
}

/// The same for what an import that was cut left, which is all before what was said here.
pub fn remove_former(tx: &mut Tx, thread: ThreadId) -> Result<bool> {
    remove_first(tx, thread, 0)
}

fn remove_first(tx: &mut Tx, thread: ThreadId, before: i64) -> Result<bool> {
    let sql =
        "SELECT seq, (SELECT coalesce(sum(length(body)), 0) FROM parts WHERE message = messages.seq) FROM messages
               WHERE thread = ?1 AND seq < ?2 ORDER BY seq LIMIT ?3";
    let first = tx.all(sql, (thread, before, MESSAGES), |row| Ok((row.get(0)?, row.get(1)?)))?;
    let Some(last) = last_of(&first) else { return Ok(false) };
    let held = "message IN (SELECT seq FROM messages WHERE thread = ?1 AND seq <= ?2)";
    let files = attachments::all_held(tx, held, (thread, last))?;
    tx.execute("DELETE FROM messages WHERE thread = ?1 AND seq <= ?2", (thread, last))?;
    attachments::let_go(tx, files).map(|()| true)
}

/// The last of these messages that goes with the first, each with what it weighs.
fn last_of(messages: &[(i64, i64)]) -> Option<i64> {
    let mut room = BYTES;
    let fits = |(_, bytes): &&(i64, i64)| {
        let fits = room > 0;
        room -= bytes;
        fits
    };
    messages.iter().take_while(fits).last().map(|(seq, _)| *seq)
}

/// Says again in another conversation all that was said in one up to `seq`, that message included.
pub fn copy_through(tx: &mut Tx, from: ThreadId, seq: i64, to: ThreadId) -> Result<()> {
    let mut turns = HashMap::<TurnId, TurnId>::new();
    let mut copies = HashMap::<MessageId, MessageId>::new();
    let said =
        tx.all("SELECT seq, data FROM messages WHERE thread = ?1 AND seq <= ?2 ORDER BY seq", (from, seq), |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
    for (seq, data) in said {
        let head = serde_json::from_str::<Head>(&data)?;
        let state = if head.state == MessageState::Streaming { MessageState::Complete } else { head.state };
        let turn_id = *turns.entry(head.turn_id).or_insert_with(TurnId::new);
        let id = *copies.entry(head.id).or_insert_with(MessageId::new);
        let copy = place(tx, &Head { id, thread_id: to, turn_id, state, ..head })?;
        let parts =
            "INSERT INTO parts (message, idx, head, body) SELECT ?2, idx, head, body FROM parts WHERE message = ?1";
        tx.execute(parts, (seq, copy))?;
        attachments::hold_too(tx, seq, copy)?;
    }
    // What a proof quotes is in the copy too, and stays there once the other conversation is gone.
    let proofs = r#"SELECT parts.seq, head ->> '$.proofSource.messageId' FROM parts JOIN messages ON messages.seq = message
                    WHERE thread = ?1 AND head LIKE '%"proofSource"%'"#;
    let quote = "UPDATE parts SET head = json_set(head, '$.proofSource.messageId', ?2) WHERE seq = ?1";
    for (part, quoted) in
        tx.all(proofs, [to], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Option<MessageId>>(1)?)))?
    {
        if let Some(copy) = quoted.and_then(|quoted| copies.get(&quoted)) {
            tx.execute(quote, (part, copy))?;
        }
    }
    for (old, new) in turns {
        let turn = tx.get::<Turn>(old)?;
        let over = !matches!(turn.status, TurnStatus::Queued | TurnStatus::Running);
        let status = if over { turn.status } else { TurnStatus::Stopped };
        let finished_at = turn.finished_at.or(Some(tx.now));
        // What it cost was paid once, in the conversation it comes from.
        tx.put(&Turn { id: new, thread_id: to, status, finished_at, usage: None, ..turn })?;
    }
    came_late(tx, to)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_change_takes_out_no_more_than_others_wait_for() {
        let messages = |sizes: &[i64]| (1..).zip(sizes.iter().copied()).collect::<Vec<(i64, i64)>>();
        assert_eq!(last_of(&messages(&[])), None);
        assert_eq!(last_of(&messages(&[10, 20, 30])), Some(3));
        assert_eq!(last_of(&messages(&[BYTES, 1])), Some(1));
        assert_eq!(last_of(&messages(&[1, 50 * BYTES, 1])), Some(2), "one that is larger than that still goes");
    }
}
