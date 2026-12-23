//! Which conversation of its own an agent has, as it says, and how far that goes.

use super::Run;
use crate::{error::Result, providers::pi, store::Tx, turns::left};
use agents::Event;
use api::{threads::Thread, turns::Turn};
use serde::{Deserialize, Serialize};
use std::mem::take;

/// The conversation an agent opened [ahead](crate::turns::ahead) of its first prompt, and what it runs on. Neither is
/// worth keeping if no prompt comes.
#[derive(Default, Serialize, Deserialize)]
pub struct Early {
    pub session: Option<String>,
    pub model: Option<String>,
}

impl Run {
    /// It has a prompt to work on.
    pub fn takes_up(&mut self, tx: &mut Tx, turn: Option<&Turn>) -> Result<()> {
        self.turn = turn.map(|turn| turn.id);
        (self.yields, self.is_kept) = (false, false);
        self.account = turn.map(|turn| turn.execution.account_id).or(self.account);
        let Early { session, model } = take(&mut self.early);
        let session = session.map(|id| Event::Session { id, resume_at: None });
        session.into_iter().chain(model.map(Event::Model)).try_for_each(|event| self.apply(tx, event))
    }

    /// The agent says which conversation of its own this is.
    pub(super) fn name(&mut self, tx: &mut Tx, id: String, resume_at: Option<String>) -> Result<()> {
        let thread = tx.get::<Thread>(self.thread)?;
        if thread.session_generation != self.generation {
            return left::named(tx, self.thread, self.generation, id);
        }
        self.resume_at = resume_at;
        if thread.session_id.as_ref() != Some(&id) || thread.session_resume_at.is_some() {
            tx.edit(self.thread, |thread: &mut Thread| {
                (thread.session_id, thread.session_resume_at) = (Some(id), None);
            })?;
        }
        Ok(())
    }

    /// The file its conversation is in ends on what it can go back to.
    pub(super) fn wrote(&mut self, tx: &Tx, file: &str) -> Result<()> {
        let id = tx.get::<Thread>(self.thread)?.session_id;
        self.resume_at = pi::last_entry(&self.session, id.as_deref(), file);
        Ok(())
    }
}
