//! What was asked of a contact, or by one, when the contact [goes](crate::contacts) from the machine that is linked to
//! it to the home. An agent of any machine goes on waiting for the same answer: it comes to the home now, which tells
//! that machine.

use super::{Relay, files::withdrawals, is_ours};
use crate::{
    contacts::{
        Known, notice,
        offer::Touch,
        operator, relations,
        requests::{Kept, all, keep},
    },
    error::Result,
    store::Tx,
};
use api::{
    Time,
    contacts::{Direction, Outcome, Request, Stage},
};
use std::mem;

/// The contact is at the home now. What an agent of this machine asked of it stays, for its owner may take that back,
/// and the rest went with the contact.
pub fn part(tx: &mut Tx, contact: &str) -> Result<()> {
    let (own, requests) = (tx.app, all(tx)?);
    let stays = |one: &Kept| one.shown.core_id != contact || is_ours(own, &one.shown);
    let (mut requests, gone): (Vec<_>, Vec<_>) = requests.into_iter().partition(stays);
    for one in requests.iter_mut().filter(|one| one.shown.core_id == contact) {
        (one.pending_send, one.pending_cancel) = (false, false);
        let cancel_to = mem::take(&mut one.relay.cancel_to);
        one.relay = Relay { through_host: true, cancel_to, ..Relay::default() };
    }
    keep(tx, requests)?;
    // Its owner is asked at the home, if at all.
    gone.iter().try_for_each(|one| operator::withdraw(tx, &one.shown.id))
}

/// What comes with a contact goes on here. The other machine may say all of it again, with what changed meanwhile.
pub fn adopt(tx: &mut Tx, known: &Known, handed: Vec<Kept>) -> Result<()> {
    let (now, withdrawn, mut requests) = (tx.now, withdrawals(tx)?, all(tx)?);
    let (mut over, mut new) = (vec![], vec![]);
    for mut copy in handed {
        copy.shown.contact.clone_from(&known.name);
        copy.shown.relation.iter_mut().for_each(|relation| relation.contact.clone_from(&known.name));
        let Some(kept) = requests.iter_mut().find(|kept| kept.shown.id == copy.shown.id) else {
            let Relay { pending_member, threads, .. } = copy.relay;
            copy.relay = Relay { pending_member, threads, ..Relay::default() };
            if (copy.shown.direction, copy.shown.status) == (Direction::In, Outcome::Pending) {
                // Its plan names what is on the other machine, and no yes to that holds here.
                (copy.shown.stage, copy.shown.plan) = (copy.shown.stage.map(|_| Stage::Bot), None);
            }
            let is_it = |id: &str, from: &str| (id, from) == (&copy.shown.id, &copy.shown.from.core_id);
            if let Some(one) = withdrawn.iter().find(|one| is_it(&one.id, &one.from)) {
                withdraw(&mut copy, one.at);
            }
            new.push(copy.clone());
            requests.push(copy);
            continue;
        };
        let is_same = (&kept.shown.core_id, kept.shown.direction) == (&copy.shown.core_id, copy.shown.direction);
        if is_same && meet(kept, copy, now) {
            over.push(kept.clone());
        }
    }
    keep(tx, requests)?;
    for one in over {
        match one.shown.direction {
            Direction::In => operator::withdraw(tx, &one.shown.id)?,
            Direction::Out => notice::tell_asker(tx, &one, &[])?,
        }
    }
    let waits = |one: &&Kept| {
        let Request { direction, status, stage, .. } = one.shown;
        (direction, status, stage) == (Direction::In, Outcome::Pending, Some(Stage::Bot))
    };
    new.iter().filter(waits).try_for_each(|one| operator::came(tx, known, &one.shown))
}

/// Whoever asked took it back before it was here.
fn withdraw(Kept { shown, pending_send, pending_cancel, relay, .. }: &mut Kept, at: Time) {
    if shown.direction != Direction::Out || !matches!(shown.status, Outcome::Pending | Outcome::Accepted) {
        return;
    }
    (*pending_send, *pending_cancel) = (false, shown.status == Outcome::Pending);
    (shown.status, shown.decided_at) = (Outcome::Cancelled, Some(at));
    (shown.stage, shown.plan, shown.relation) = (None, None, None);
    *relay = Relay::default();
}

/// One that this machine has too, and what the other knows of it. Whether it is over by that. What was decided here
/// stays.
fn meet(kept: &mut Kept, copy: Kept, now: Time) -> bool {
    let is_waiting = |one: &Kept| one.shown.status == Outcome::Pending;
    let is_own = kept.relay.holder.is_none() && !kept.relay.through_host;
    if !is_own {
        // It was asked by the other machine, and is this one's to ask from now on.
        let Relay { holder, mut cancel_to, .. } = mem::take(&mut kept.relay);
        cancel_to.retain(|other| Some(other) != holder.as_ref());
        kept.relay.cancel_to = cancel_to;
        let may_have = is_waiting(&copy) || copy.pending_cancel || copy.shown.status == Outcome::Accepted;
        kept.pending_cancel |= kept.shown.status == Outcome::Cancelled && may_have;
        kept.pending_send |= is_waiting(kept) && is_waiting(&copy) && copy.pending_send;
    }
    if !is_waiting(kept) || is_waiting(&copy) {
        return false;
    }
    let is_told = copy.shown.status != Outcome::Cancelled || copy.shown.direction == Direction::In;
    let Request { decided_at, decided_by, status, reason, project, relation, .. } = copy.shown;
    let shown = &mut kept.shown;
    (shown.status, shown.decided_by, shown.decided_at) = (status, decided_by, decided_at.or(Some(now)));
    (shown.reason, shown.project, shown.relation, shown.stage) = (reason, project, relation, None);
    kept.own_end = copy.own_end && status == Outcome::Refused && decided_by.is_none();
    (kept.pending_send, kept.pending_cancel) = (copy.pending_send, copy.pending_cancel);
    is_told
}

/// Those that come with a contact and may begin here. One of a request that was taken back does not, and the contact
/// hears that it ended.
pub fn wanted(tx: &mut Tx, contact: &str, touches: Vec<Touch>) -> Result<Vec<Touch>> {
    let is_over = |one: &Kept| one.is_out_to(contact) && one.shown.status == Outcome::Cancelled;
    let over: Vec<String> = all(tx)?.into_iter().filter(is_over).map(|one| one.shown.id).collect();
    let (over, wanted): (Vec<_>, Vec<_>) = touches.into_iter().partition(|touch| over.contains(&touch.request_id));
    over.iter().try_for_each(|touch| relations::withdraw(tx, contact, &touch.id))?;
    Ok(wanted)
}
