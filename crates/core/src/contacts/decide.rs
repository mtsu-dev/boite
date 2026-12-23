//! What the owner says of a [request](super::requests): that nobody waits for it any more, or what a contact gets.

use super::{
    find, machines,
    operator::{self, Answer, DECLINED, connect, pending, settle},
    requests::{Kept, all, edit, say},
};
use crate::{
    error::{Error, Result},
    router::Ctx,
    store::{Db, Tx},
    words,
};
use api::contacts::{DecideParams, Decider, Direction, IdParams, Outcome, Request, Stage, Taken, Want};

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
    if let Some(taken) = machines::cancel(tx, &before)? {
        return Ok(taken);
    }
    // One that the Operator still has went to nobody.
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

/// The owner answers one of a contact: with a project, with a conversation, or not. One that the Operator has goes on
/// as it planned, or as it sees fit when it planned nothing: a project alone would leave who asked with nobody to
/// write to.
pub async fn decide(ctx: Ctx, asked: DecideParams) -> Result<Request> {
    let DecideParams { id, accept, project_id, thread_id, reason } = asked;
    if accept && thread_id.is_none() && ctx.app.read(|view| is_operators(&pending(view, &id, Direction::In)?, view))? {
        return operator::accept(ctx, id).await;
    }
    ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| {
        let answer = if !accept {
            let reason = reason.filter(|reason| !reason.is_empty());
            let reason = reason.map(|reason| words::text("reason", &reason, 500, true)).transpose()?;
            Answer::Refused(reason.unwrap_or_else(|| DECLINED.into()))
        } else if let Some(thread) = thread_id {
            let asked = pending(tx, &id, Direction::In)?.shown;
            if operator::living(tx)?.is_none() || matches!(asked.want, None | Some(Want::Share)) {
                let why = "contacts.decide.threadId: expected a request for a thread, on a core with a Contacts mochi";
                return Err(Error::Invalid(why.into()));
            }
            return connect(tx, &id, &thread.into(), Decider::Owner);
        } else {
            Answer::Opened(project_id.unwrap_or_default())
        };
        settle(tx, &id, Decider::Owner, answer)
    })
}

/// Whether a yes lets the Operator go on, or does what it planned.
fn is_operators(request: &Kept, db: &Db) -> Result<bool> {
    let shown = &request.shown;
    let has_it = matches!(shown.stage, Some(Stage::Bot | Stage::Owner));
    let wants_thread = matches!(shown.want, Some(Want::Talk | Want::Thread));
    Ok((shown.plan.is_some() || has_it && wants_thread) && operator::living(db)?.is_some())
}
