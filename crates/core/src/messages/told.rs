//! What an agent is told for a turn.

use super::{activity_of, head, history, is_command, opening, said, stopped};
use crate::{brain, error::Result, goals, origin, plugins, store::Tx, turns};
use api::{
    ThreadId, TurnId,
    messages::{Attachment, Role},
    turns::{Given, Handover, Turn},
};

/// What a turn asks for, in the words of its agent and without what was said before.
pub fn request(tx: &Tx, turn: TurnId) -> Result<(String, Vec<Attachment>)> {
    let row = tx.get::<Turn>(turn)?;
    let is_new = turns::session_of(tx, &tx.get(row.thread_id)?, Some(&row))?.session.is_none();
    asks(tx, opening(tx, turn)?, turn, is_new)
}

fn asks(tx: &Tx, message: i64, turn: TurnId, is_new: bool) -> Result<(String, Vec<Attachment>)> {
    let ((mut text, attachments), head) = (said(tx, message)?, head(tx, message)?);
    if let Some(own) = activity_of(tx, turn)?.filter(|_| head.role == Role::User) {
        text = goals::told(own, &text);
    }
    text = expanded(tx, head.thread_id, text)?;
    text = origin::told(origin::script_of(tx, message)?.as_ref(), text);
    if !is_command(&text) {
        text = crate::moves::note(tx, message)? + &origin::note(tx, &tx.get(head.thread_id)?, message, is_new)? + &text;
    }
    Ok((text, attachments))
}

/// What a person says with what they call by its name in it: a skill of theirs, or something that a plugin brings.
pub fn expanded(db: &Tx, thread: ThreadId, text: String) -> Result<String> {
    plugins::expand(db.app, db, thread, brain::expand(db.app, db, thread, text)?)
}

/// The same after what was said before, when its agent knows nothing of it. The process it goes to may have received an
/// earlier turn that it stopped.
pub fn prompt(tx: &Tx, turn: TurnId, received: Option<TurnId>) -> Result<(String, Vec<Attachment>)> {
    let (message, row) = (opening(tx, turn)?, tx.get::<Turn>(turn)?);
    let its = turns::session_of(tx, &tx.get(row.thread_id)?, Some(&row))?;
    let is_new = its.session.is_none();
    let (mut text, mut attachments) = asks(tx, message, turn, is_new)?;
    // Nothing goes before a command, or it would be none. A session that takes the place of another one still hears what
    // was said with whatever comes first: nobody tells it later.
    let is_command = is_command(&text);
    let is_told = if is_command { is_new && its.generation > 0 } else { is_new || its.missed.is_some() };
    if is_told {
        let (since, sees) = ((its.missed, its.is_summed), turns::sees(tx, &row)?);
        (text, attachments) = history::tell(tx, row.thread_id, since, message, (text, attachments), sees)?;
    } else if !is_command {
        (text, attachments) = stopped::recall(tx, row.thread_id, message, text, attachments, received)?;
    }
    Ok((text, attachments))
}

/// What a turn on another account has its agent told, and whether it goes on where that account left.
pub fn handover(tx: &Tx, turn: TurnId) -> Result<Option<Handover>> {
    let message = opening(tx, turn)?;
    let turn = tx.get::<Turn>(turn)?;
    let its = turns::session_of(tx, &tx.get(turn.thread_id)?, Some(&turn))?;
    let session = if its.session.is_none() { Given::Fresh } else { Given::Resumed };
    if session == Given::Resumed && its.missed.is_none() {
        return Ok(None);
    }
    let told = history::so_far(tx, turn.thread_id, its.missed, message)?;
    let told = told.map(|(_, told, _)| told).or((session == Given::Resumed).then(Handover::default));
    Ok(told.map(|told| Handover { session, ..told }))
}
