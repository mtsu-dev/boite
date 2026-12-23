//! What an agent is told when a turn begins.

use super::{activity_of, head, history, missed, opening, said, so_far};
use crate::{attachments, brain, error::Result, goals, moves, origin, store::Tx, threads};
use api::{
    TurnId,
    messages::{Attachment, Role},
    threads::Thread,
    turns::Handover,
};

/// What an agent is told for a turn: the prompt, after what was said before when it knows nothing of it.
pub fn prompt(tx: &Tx, turn: TurnId) -> Result<(String, Vec<Attachment>)> {
    let message = opening(tx, turn)?;
    let ((mut text, attachments), head) = (said(tx, message)?, head(tx, message)?);
    if text.trim().is_empty()
        && let Some(spoken) = attachments::spoken(tx, turn, &attachments)?
    {
        text = spoken;
    }
    if let Some(own) = activity_of(tx, turn)?.filter(|_| head.role == Role::User) {
        text = goals::told(own, &text);
    }
    let thread = tx.get::<Thread>(head.thread_id)?;
    let is_new = thread.session_id.is_none();
    text = brain::expand(tx, head.thread_id, text)?;
    // A command of the agent has to come first.
    if !text.starts_with('/') {
        text = moves::note(tx, message)? + &origin::note(tx, message, is_new)? + &text;
    }
    if is_new {
        text = history::tell(tx, thread.id, message, text)?;
    } else if let Some(known) = threads::missed_since(tx, &thread)? {
        text = history::tell_missed(tx, thread.id, known, message, text)?;
    }
    Ok((text, attachments))
}

/// What a turn has an agent told that knows nothing of its conversation, or not all of it.
pub fn handover(tx: &Tx, turn: TurnId) -> Result<Option<Handover>> {
    let message = opening(tx, turn)?;
    let thread = tx.get::<Thread>(head(tx, message)?.thread_id)?;
    if thread.session_id.is_none() {
        return Ok(so_far(tx, thread.id, message)?.map(|(_, handover)| handover));
    }
    let Some(known) = threads::missed_since(tx, &thread)? else { return Ok(None) };
    Ok(missed(tx, thread.id, known, message)?.filter(|told| told.chars > 0))
}
