//! A process that leaves while its conversation goes on in another one, and what it had yet to read.
//!
//! An agent begins a turn by itself to read how something ended that it had left running. One that leaves would be
//! ended in the middle of that turn, and its words belong to a session that nobody goes on with. So it begins none:
//! what woke it is [handed on](Run::hands_on) to the process after it, once this one is gone.

use super::Run;
use crate::{background, error::Result, store::Tx, turns};
use agents::Event;
use api::{threads::Thread, turns::Turn};
use serde::{Deserialize, Serialize};

/// Whether another process comes after this one.
#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Leaves {
    #[default]
    No,
    /// Its input is closed.
    Closed,
    /// The same, because a person stopped all of it: nothing wakes the next one.
    Stopped,
}

/// What a process has yet to read as it leaves.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Unread {
    /// What ended of its background work since it last asked its model.
    ended: Vec<String>,
    /// It was about to begin a turn for that.
    begins: bool,
    /// Its turn goes on in a copy of its conversation, which ends before that.
    swapped: bool,
}

impl Run {
    /// Whether it has no turn to begin any more: its conversation goes on in another process, or in another session.
    pub(super) fn is_left(&self, tx: &Tx) -> Result<bool> {
        if self.leaves != Leaves::No {
            return Ok(true);
        }
        let thread = tx.get::<Thread>(self.thread)?;
        let next = turns::active(tx, self.thread)?.into_iter().next();
        let is_old = turns::session_of(tx, &thread, next.as_ref())?.generation != self.generation;
        // One whose conversation went to another folder keeps what it left running in this one.
        let stays = !self.background.is_empty() && thread.cwd != self.session.cwd;
        Ok(is_old && !stays)
    }

    /// It begins a turn that is not its own any more. A wake is none of it: the core has a timer for that.
    pub(super) fn begins_late(&mut self, is_wake: bool) {
        self.unread.begins |= !is_wake;
        self.is_late = true;
    }

    /// Its turn stopped for a copy. Whether it goes on there shows in the session of the conversation.
    pub(super) fn swapped(&mut self, tx: &Tx) -> Result<()> {
        self.unread.swapped = tx.get::<Thread>(self.thread)?.session_generation != self.generation;
        Ok(())
    }

    /// Keeps in mind what it tells of its background work until it asks its model again, which is how it reads that.
    pub(super) fn follows_work(&mut self, tx: &mut Tx, event: Event) -> Result<()> {
        let before = self.background.iter().map(|record| record.task.id.clone()).collect::<Vec<_>>();
        match event {
            Event::Background(tasks) => background::follow(tx, self.thread, self.turn, &mut self.background, tasks)?,
            Event::Over { id, state } => background::over(tx, self.thread, &mut self.background, &id, state)?,
            _ => {}
        }
        let runs = |id: &String| self.background.iter().any(|record| record.task.id == *id);
        let gone = before.into_iter().filter(|id| !runs(id)).collect::<Vec<_>>();
        self.unread.ended.extend(gone);
        Ok(())
    }

    /// It asks its model, which reads all that ended before.
    pub(super) fn has_read(&mut self) {
        self.unread.ended.clear();
    }

    /// The process is gone. What it was about to read is for the one after it.
    pub fn hands_on(&mut self, tx: &mut Tx) -> Result<()> {
        let Unread { ended, begins, swapped } = std::mem::take(&mut self.unread);
        // Any other one that did not begin a turn never does, or has read what ended without a word.
        let is_unread = begins || swapped && !ended.is_empty();
        if !is_unread || self.leaves == Leaves::Stopped {
            return Ok(());
        }
        let thread = tx.get::<Thread>(self.thread)?;
        let mut records = background::ended(tx, self.thread)?;
        records.retain(|record| record.session_generation == self.generation);
        if ended.is_empty() {
            // It ended just as the last request went out.
            records.drain(..records.len().saturating_sub(1));
        } else {
            records.retain(|record| ended.contains(&record.task.id));
        }
        // What a person took out of the conversation is over with what it had started.
        let mut kept = vec![];
        for record in records {
            let turn = record.parent_turn_id.map(|turn| tx.find::<Turn>(turn)).transpose()?;
            if turn.is_none_or(|turn| turn.is_some_and(|turn| turn.thread_id == self.thread)) {
                kept.push(record);
            }
        }
        let is_same = swapped || thread.session_generation == self.generation;
        if thread.archived || kept.is_empty() && !is_same {
            return Ok(());
        }
        background::hand_on(tx, self.thread, &kept)
    }
}
