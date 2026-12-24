//! What the clients saw of a message ahead of the journal, for a core that finds the agent gone.

use super::{Mask, Open, Run};
use crate::{
    error::Result,
    hub::Running,
    messages::{self, Place},
    store::Tx,
};
use api::{
    MessageId, ThreadId,
    messages::{Part, Text, Thinking},
};
use std::mem::take;

/// A part of a message, and its place in it.
pub type Ahead = (MessageId, usize, Part);

impl Run {
    /// Its answer grows, and its row would have all of that. What a call printed is not in there, nor is an end that may
    /// be the start of a secret.
    pub fn is_all_told(&self) -> bool {
        let open = self.writing.as_ref().and_then(|writing| writing.open.as_ref());
        open.is_some_and(|open| !open.mask.holds()) && !self.is_calling()
    }

    /// Its core leaves. The host has all of that as well, unless it ends too.
    pub fn leave(tx: &mut Tx, thread: ThreadId, running: &Running) -> Result<()> {
        let ahead: Vec<_> = running.parts.iter().map(|((message, index), part)| (message, index, part)).collect();
        if !ahead.is_empty() {
            let sql = "UPDATE runs SET data = json_set(data, '$.ahead', json(?2)) WHERE id = ?1";
            tx.execute(sql, (thread, serde_json::to_string(&ahead)?))?;
        }
        Ok(())
    }

    /// The host did end: nothing else has that any more.
    pub fn catch_up(&mut self, tx: &mut Tx) -> Result<()> {
        let ahead = take(&mut self.ahead);
        let Some(writing) = &mut self.writing else { return Ok(()) };
        for (id, index, part) in ahead {
            let (thinking, text, since) = match part {
                Part::Text(Text { text, .. }) => (false, text, None),
                Part::Thinking(Thinking { text, started_at, .. }) => (true, text, started_at),
                // Its call may be of a message before the one it writes.
                call => {
                    if let Some(message) = tx.one("SELECT seq FROM messages WHERE id = ?1", [id])? {
                        messages::put(tx, Place { message, index }, &call)?;
                    }
                    continue;
                }
            };
            writing.parts = writing.parts.max(index + 1);
            writing.open = Some(Open { index, thinking, text, since: since.unwrap_or(tx.now), mask: Mask::default() });
        }
        Ok(())
    }
}
