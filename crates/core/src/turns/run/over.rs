//! How a turn ends for the process that worked on it.

use super::{Leaves, Run, marks};
use crate::{
    artifacts::answers,
    background, drafts,
    error::Result,
    logs::story,
    processes,
    store::Tx,
    turns::{
        LEAVE, ahead,
        ends::{End, end},
        resume::lose_session,
        session::wanted,
    },
};
use agents::{Failure, Outcome};
use api::{
    ThreadId, Time, TurnId,
    branches::Checkpoint,
    threads::{BackgroundEnd, Thread},
    turns::Turn,
};
use std::mem::take;

impl Run {
    /// The process has nothing more to say in this turn, whether it said so or not.
    pub fn end(&mut self, tx: &mut Tx, turn: TurnId, how: End) -> Result<()> {
        self.leave_calls(tx)?;
        drafts::untell(tx, self.thread)?;
        self.writing = None;
        self.requests.clear();
        self.show_context(tx)?;
        self.keep_cache(tx)?;
        let thread = tx.get::<Thread>(self.thread)?;
        let is_here = thread.session_generation == self.generation;
        let session = thread.session_id.filter(|_| is_here);
        if let Some((entry, session_id)) = self.resume_at.take().zip(session) {
            tx.edit(turn, |turn: &mut Turn| turn.checkpoint = Some(Checkpoint { session_id, entry }))?;
        }
        self.background.iter_mut().for_each(|left| left.checkpoint_turn_id = Some(turn));
        let leaves_by = self.leaves_by.take();
        self.note_outbound(|| leaves_by.unwrap_or_else(host::outbound));
        // Whoever hears of this end asks what is left running.
        tx.put(&*self)?;
        if thread.archived {
            background::cancel(tx, self.thread, &mut self.background)?;
        }
        // However an agent takes it, one that was told to stop has stopped. It may not have heard of it yet.
        let untold = "SELECT 1 FROM commands WHERE thread = ?1 AND data = '\"Interrupt\"'";
        let is_asked = tx.one::<i64>(untold, [self.thread])?.is_some();
        let starts_over = take(&mut self.starts_over) && !is_asked;
        let swaps = take(&mut self.swaps) && !self.interrupted && !is_asked;
        if (self.interrupted || is_asked)
            && !starts_over
            && is_here
            && let End::Said(Outcome::Failed { why: Failure::Lost, .. }) = how
        {
            lose_session(tx, self.thread)?;
        }
        let how = match how {
            End::Said(Outcome::Done) => how,
            _ if starts_over => End::StartsOver,
            _ if swaps => End::Swaps,
            End::Said(Outcome::Failed { .. }) | End::Cut { .. } if self.interrupted || is_asked => {
                End::Said(Outcome::Stopped)
            }
            End::Said(Outcome::Failed { why: Failure::SignedOut, .. }) if !self.yields && self.had_old_key(tx) => {
                End::HadOldKey
            }
            how => how,
        };
        let yielded = take(&mut self.yields) && !self.interrupted && !is_asked && !starts_over;
        let how = if yielded { self.gives_way(tx, turn, how)? } else { how };
        let pictures = take(&mut self.pictures);
        if let End::Said(_) | End::Cut { .. } = how {
            answers::show(tx, self.thread, turn, pictures)?;
        }
        (self.turn, self.progress, self.interrupted, self.tuned) = (None, None, false, None);
        self.is_deaf = false;
        self.told_at = Time::default();
        self.last = Some(turn);
        story::complained(turn, &take(&mut self.complaint));
        let is_swap = matches!(how, End::Swaps);
        end(tx, turn, how, self.usage.take())?;
        if is_swap { self.swapped(tx) } else { Ok(()) }
    }

    /// Whether the key it was refused with is no longer that of the gateway. It takes no other prompt then.
    fn had_old_key(&mut self, tx: &Tx) -> bool {
        let Ok((_, _, env)) = wanted(tx.app, tx, self.thread) else { return false };
        let (_, key) = marks(&env);
        self.key.take_if(|has| *has != key).is_some()
    }

    /// The end of a turn that was to stop for a message that waits. That one says what this turn was told again, unless
    /// this very process goes on with it.
    fn gives_way(&mut self, tx: &mut Tx, turn: TurnId, how: End) -> Result<End> {
        self.is_kept = matches!(how, End::Said(Outcome::Stopped | Outcome::Failed { .. }));
        let why = match how {
            End::Said(Outcome::Failed { message, .. }) => message,
            End::Cut { why, .. } => why,
            End::Said(Outcome::Stopped) => {
                let session = tx.get::<Thread>(self.thread)?.session_id;
                self.received = Some(turn);
                // The message that waits begins with this end, and is written for the agent that is known here.
                tx.put(&*self)?;
                tx.edit(turn, |turn: &mut Turn| turn.execution.queued_input_session = session)?;
                return Ok(how);
            }
            End::Said(Outcome::Done) | End::GaveWay { .. } | End::StartsOver | End::HadOldKey | End::Swaps => {
                return Ok(how);
            }
        };
        tx.edit(turn, |turn: &mut Turn| turn.execution.queued_input_interrupted = Some(true))?;
        Ok(End::GaveWay { why })
    }

    /// Whether the process was told to go, with what it left running and what it would have started. What a person stops
    /// is no loss, and [another one](ahead::goes) comes after it, even when it was over before it heard that.
    pub fn goes(&mut self, tx: &mut Tx) -> Result<bool> {
        let is_told = tx.execute("DELETE FROM commands WHERE thread = ?1 AND data = ?2", (self.thread, LEAVE))? > 0;
        if is_told {
            background::cancel(tx, self.thread, &mut self.background)?;
            self.jobs.clear();
            self.leaves = Leaves::Stopped;
            ahead::goes(tx, self.thread)?;
        }
        Ok(is_told)
    }

    /// The process is over, and with it what it left running, what [else](agents::Codec::lost) it had, and what it would
    /// have started.
    pub fn lose_work(&mut self, tx: &mut Tx, mut more: Vec<String>, why: BackgroundEnd) -> Result<()> {
        if self.goes(tx)? {
            return Ok(());
        }
        more.extend(take(&mut self.jobs).iter().map(|job| format!("scheduled job: {job}")));
        background::lose(tx, self.thread, &mut self.background, more, why)
    }

    /// The process is over.
    pub fn forget(tx: &mut Tx, thread: ThreadId) -> Result<()> {
        if tx.one::<i64>("SELECT 1 FROM runs WHERE id = ?1", [thread])?.is_some() {
            tx.remove::<Self>(thread)?;
            processes::note(tx, thread, &[])?;
            tx.then(|app| app.providers.ended.notify_waiters());
        }
        Ok(())
    }
}
