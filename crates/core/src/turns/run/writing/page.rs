//! Where an answer goes on after something came between: a file, a prompt or a letter.

use super::{Run, Writing};
use crate::{
    error::Result,
    messages,
    store::{Db, Tx},
};
use api::{ThreadId, messages::MessageState};

impl Run {
    /// Whether something was added after this message. A page has its place in the answer, or after it.
    pub(super) fn is_followed(&self, db: &Db) -> Result<bool> {
        let Some(writing) = &self.writing else { return Ok(false) };
        let later = "SELECT 1 FROM messages WHERE turn = ?1 AND seq > ?2 AND NOT EXISTS
                       (SELECT 1 FROM parts WHERE message = messages.seq AND head ->> 'view' IS NOT NULL) LIMIT 1";
        let is_added = db.one::<i64>(later, (self.turn, writing.message))?.is_some();
        Ok(is_added || last_letter(db, self.thread)? > writing.letter)
    }

    /// Goes on in a new message after what was added.
    pub(super) fn turn_the_page(&mut self, tx: &mut Tx) -> Result<()> {
        let Some(turn) = self.turn.filter(|_| self.writing.is_some()) else { return Ok(()) };
        if !self.is_followed(tx)? {
            return Ok(());
        }
        let Some(writing) = &self.writing else { return Ok(()) };
        // The end of a call that runs is still to be written there.
        if writing.calls.values().all(|call| call.running.is_none()) {
            messages::close(tx, turn, MessageState::Complete)?;
        }
        let Some(Writing { calls, unseen, .. }) = self.writing.take() else { return Ok(()) };
        let new = self.writing(tx)?;
        (new.calls, new.unseen) = (calls, unseen);
        Ok(())
    }
}

/// The newest letter from or to a conversation.
pub(super) fn last_letter(db: &Db, thread: ThreadId) -> Result<i64> {
    let sql = "SELECT max((SELECT ifnull(max(seq), 0) FROM letters WHERE sender = ?1),
                          (SELECT ifnull(max(seq), 0) FROM letters WHERE reader = ?1))";
    Ok(db.one(sql, [thread])?.unwrap_or(0))
}
