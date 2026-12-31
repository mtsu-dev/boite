//! What was said there in a conversation that went on here too, once a person went back to that Boite. The two never
//! run at once, so all of it came after what was said here, and stands behind it.

use super::{
    Old,
    marks::{WORDS, came, mark, moved},
};
use crate::{error::Result, messages};
use api::{Time, threads::Thread, turns::TurnStatus};

impl Old {
    /// Brings in what is new in a conversation, whose row there is this one.
    pub(super) fn both(&self, there: &Thread) -> Result<()> {
        let id = there.id;
        let (came, here) = self.app.read(|view| Ok((came(view, id)?, moved(view, id)?)))?;
        // One with [`WORDS`] was put back on the list just before: what is not here of it was said since.
        let Some(since) = came.filter(|came| *came >= WORDS && *came < there.updated_at && here.is_some()) else {
            return Ok(());
        };
        let mut turns = self.turns(there)?;
        let said = self.all_said(id, Some(since), &turns)?;
        turns.retain(|turn| turn.queued_at > since);
        // Its agent ended with that Boite, and what was said here is news to it: a person says whether it goes on.
        for turn in turns.iter_mut().filter(|turn| turn.finished_at.is_none()) {
            (turn.status, turn.finished_at) = (TurnStatus::Stopped, turn.started_at.or(Some(turn.queued_at)));
        }
        self.app.write(|tx| {
            self.turns_in(tx, &turns)?;
            messages::came_late(tx, id)?;
            if said.is_some() {
                tx.edit(id, |here: &mut Thread| {
                    here.last_user_message_at = here.last_user_message_at.max(said);
                    // With the time of there it would pass for one that nothing was said in here.
                    here.updated_at = Time(there.updated_at.0 + 1);
                })?;
            }
            // What was kept beside that one is still to come, and says so by its mark.
            if since > WORDS { tx.put_document(&mark(id), &there.updated_at) } else { Ok(()) }
        })
    }
}
