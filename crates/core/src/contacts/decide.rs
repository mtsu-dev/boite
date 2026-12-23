//! What the owner says of a [request](super::requests): that nobody waits for it any more, or what a contact gets.

use super::{
    find, get, reach,
    requests::{Kept, all, edit, say},
};
use crate::{
    error::{Error, Result},
    store::Tx,
    words,
};
use api::contacts::{DecideParams, Decider, Direction, IdParams, Outcome, Project, Request, Taken};

/// Takes one back that an agent here asked. The contact hears it, if it is still one.
pub fn cancel(tx: &mut Tx, IdParams { id }: IdParams) -> Result<Taken> {
    let is_it = |request: &Kept| request.shown.id == id && request.shown.direction == Direction::Out;
    let Some(before) = all(tx)?.into_iter().find(is_it) else {
        let why = "id: expected an outgoing request of this machine; see the Contacts page";
        return Err(Error::Invalid(why.into()));
    };
    if before.shown.status != Outcome::Pending {
        return Ok(Taken { cancelled: false });
    }
    let (now, known) = (tx.now, find(tx, &before.shown.core_id)?);
    edit(tx, &id, |request| {
        (request.shown.status, request.shown.decided_at) = (Outcome::Cancelled, Some(now));
        request.shown.stage = None;
        (request.pending_send, request.pending_cancel) = (false, known.is_some());
    })?;
    if let Some(known) = known {
        say(tx, &known)?;
    }
    Ok(Taken { cancelled: true })
}

/// The owner answers one of a contact: with a project, or not.
pub fn decide(tx: &mut Tx, asked: DecideParams) -> Result<Request> {
    let DecideParams { id, accept, project_id, thread_id, reason } = asked;
    if accept {
        super::check(tx)?;
    }
    let is_it = |request: &Kept| request.shown.id == id && request.shown.direction == Direction::In;
    let before = all(tx)?.into_iter().find(is_it).filter(|request| request.shown.status == Outcome::Pending);
    let Some(before) = before else {
        return Err(Error::Invalid("id: expected a pending request from a contact".into()));
    };
    let known = get(tx, &before.shown.core_id)?;
    let (mut project, mut why) = (None, None);
    if !accept {
        let reason = reason.filter(|reason| !reason.is_empty()).map(|reason| words::text("reason", &reason, 500, true));
        why = Some(reason.transpose()?.unwrap_or_else(|| "The owner declined this request.".into()));
    } else if thread_id.is_some() {
        // A mochi puts them in touch, and the owner in its place.
        let why = "contacts.decide.threadId: expected a request for a thread, on a core with a Contacts mochi";
        return Err(Error::Invalid(why.into()));
    } else {
        let Some(id) = project_id else {
            return Err(Error::Invalid("projectId: expected the unarchived project to open".into()));
        };
        let opened = reach::grant(tx, &known.core_id, &id, None)?;
        project = Some(Project { id, name: words::start(&opened.name, 200) });
    }
    let now = tx.now;
    let request = edit(tx, &id, |request| {
        request.shown.status = if accept { Outcome::Accepted } else { Outcome::Refused };
        (request.shown.decided_by, request.shown.decided_at) = (Some(Decider::Owner), Some(now));
        (request.shown.project, request.shown.reason) = (project, why);
        (request.shown.stage, request.shown.plan) = (None, None);
        request.pending_send = true;
    })?;
    say(tx, &known)?;
    Ok(request.unwrap_or(before).view())
}
