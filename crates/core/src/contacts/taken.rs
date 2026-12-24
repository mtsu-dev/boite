//! What came here with a contact from another machine of the group. That one says it anew for as long as it did not let
//! go, and takes it back when its owner removes the contact. A contact that this machine was linked to all along is
//! merged, in two steps: the merge has a name, by which the contact says that it takes both machines for one. Until
//! then all stays where it was, and what the contact says here of the things of the other machine waits.

use super::{
    Known, ask, call, change, edit, find,
    follow::{Followed, Move},
    handing::can,
    handover::{Coming, PROBE},
    machines,
    offer::{Offer, Touch},
    operations::{Answer, Cancel, Deliver, Move as Moves, Relation, Stands},
    reach, relations,
    requests::Kept,
};
use crate::{
    App,
    error::{Result, log, refuse},
    group::{self, Member, ask::Operation},
    store::Tx,
    token,
};
use api::{
    Time,
    contacts::{ContactParams, Direction, Grant},
};
use serde::{Deserialize, Serialize};
use std::{mem, time::Duration};
use tokio::time::timeout;

pub const TAKEN: &str = "contacts:handed";
const KEPT: usize = 256;
/// How a contact hears that something waits here, in the words that every version knows.
pub const HELD: &str = "contact handover in progress";
/// How long it waits for the other machine, which may be asleep.
const HOLDS: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// The same for a contact that says nothing else until this is through, since the other machine last asked.
const HOLDS_UP: Duration = Duration::from_secs(15 * 60);
const CLOSED: &str = "No longer shared with this contact";

/// One that came, or that was here and is merged.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Taken {
    core_id: String,
    from: String,
    admission: Time,
    /// What was open to it there, as far as that machine said.
    #[serde(default)]
    grants: Vec<Grant>,
    #[serde(default)]
    relation_ids: Vec<String>,
    /// It was a contact of this machine already, since then, and stays one whatever the other says.
    #[serde(default, skip_serializing_if = "api::none")]
    merged_into: Option<Time>,
    #[serde(default, skip_serializing_if = "api::none")]
    merge_id: Option<String>,
    /// The contact takes both machines for one.
    #[serde(default, skip_serializing_if = "api::is_false")]
    followed: bool,
    #[serde(default, skip_serializing_if = "api::none")]
    waiting: Option<Waiting>,
}

/// What the contact may speak of before the other machine handed it over: the names that it has at the contact.
#[derive(Clone, Serialize, Deserialize)]
struct Waiting {
    since: Time,
    #[serde(default, skip_serializing_if = "api::none")]
    last: Option<Time>,
    answer: Vec<String>,
    cancel: Vec<String>,
    close: Vec<String>,
}

/// How it stands with a contact that this machine knew already.
pub struct Here {
    /// The name of the merge.
    pub merge: Option<String>,
    /// All that was handed over is here.
    pub is_held: bool,
}

impl Waiting {
    fn new(coming: &Coming, since: Time, now: Time) -> Self {
        let mut waiting = Self { since, last: Some(now), answer: vec![], cancel: vec![], close: vec![] };
        for request in &coming.requests {
            match request.shown.direction {
                Direction::Out => waiting.answer.push(request.shown.id.clone()),
                Direction::In => waiting.cancel.extend(request.remote_id.clone()),
            }
        }
        waiting.close.extend(coming.relations.iter().flatten().map(|touch| touch.id.clone()));
        waiting
    }

    fn is_about(&self, operation: &str, id: &str) -> bool {
        let names = match operation {
            Answer::NAME => &self.answer,
            Cancel::NAME => &self.cancel,
            _ => &self.close,
        };
        names.iter().any(|name| name == id)
    }

    fn holds(&self, from: &Known, now: Time) -> bool {
        let last = self.last.unwrap_or(self.since);
        now < self.since + HOLDS && (can(from, "moveCheck") || now < last + HOLDS_UP)
    }
}

impl Taken {
    pub fn new(coming: &Coming, relation_ids: Vec<String>) -> Self {
        Self {
            core_id: coming.contact.core_id.clone(),
            from: coming.from.clone(),
            admission: coming.contact.added_at,
            grants: coming.contact.grants.clone(),
            relation_ids,
            merged_into: None,
            merge_id: None,
            followed: false,
            waiting: None,
        }
    }

    /// Whether this is what the machine `from` handed over, for the contact as it is here now.
    fn is(&self, held: &Known, from: &str, admission: Time) -> bool {
        let since = self.merged_into.unwrap_or(self.admission);
        (&*self.core_id, &*self.from, self.admission) == (&*held.core_id, from, admission) && since == held.added_at
    }
}

pub fn keep(tx: &mut Tx, mut all: Vec<Taken>) -> Result<()> {
    all.drain(..all.len().saturating_sub(KEPT));
    tx.put_document(TAKEN, &all)
}

/// One came that was no contact here before.
pub fn note(tx: &mut Tx, one: Taken) -> Result<()> {
    let mut all: Vec<Taken> = tx.document(TAKEN)?;
    all.retain(|other| other.core_id != one.core_id);
    all.push(one);
    keep(tx, all)
}

/// Whether a contact takes both machines for one already, when the machine that hands it over did not hear so.
pub async fn is_confirmed(app: &'static App, from: &Member, offer: &Offer) -> Result<bool> {
    let contact = &offer.contact;
    let asked = app.read(|view| {
        let Some(held) = find(view, &contact.core_id)? else { return Ok(None) };
        let all: Vec<Taken> = view.document(TAKEN)?;
        let is_it = |one: &Taken| !one.followed && one.is(&held, &from.card.core_id, contact.added_at);
        Ok(all.into_iter().find(is_it).and_then(|one| one.merge_id).map(|merge| (held, merge)))
    })?;
    let Some((held, merge)) = asked.filter(|_| offer.moved.is_none()) else { return Ok(false) };
    if !can(&held, "moveCheck") && !can(contact, "moveCheck") {
        return Ok(false);
    }
    let asked = Move { check: Some(merge), ..Move::default() };
    let said = timeout(PROBE, ask::ask::<Moves>(app, &held, &asked)).await;
    Ok(matches!(said, Ok(Ok(Followed { confirmed: Some(true), .. }))))
}

/// The other machine hands over one that is here, for the first time or again. `moved` is the merge that it says was
/// made, and `is_confirmed` whether the contact said so itself. The first versions hand each over once, and let go right
/// away: nobody is asked for them.
pub fn take(
    tx: &mut Tx,
    held: &Known,
    coming: Coming,
    moved: Option<&str>,
    is_confirmed: Option<bool>,
) -> Result<Here> {
    let mut all: Vec<Taken> = tx.document(TAKEN)?;
    let place = all.iter().position(|one| one.is(held, &coming.from, coming.contact.added_at));
    if moved.is_some() && moved != place.and_then(|place| all[place].merge_id.as_deref()) {
        refuse!("contact.hand: the merge changed");
    }
    let mut one = place.map_or_else(
        || Taken {
            grants: vec![],
            merged_into: Some(held.added_at),
            merge_id: Some(token::new()),
            ..Taken::new(&coming, vec![])
        },
        |place| all.remove(place),
    );
    let is_sent = |request: &Kept| !request.pending_send && !request.pending_cancel;
    if one.merged_into.is_some() && !one.followed && is_confirmed.is_none() && !coming.requests.iter().all(is_sent) {
        // Whether the contact heard of those is known there alone, and it does not say so a second time.
        refuse!("contact.hand: update the member before moving pending requests");
    }
    one.followed |= moved.is_some() || is_confirmed.unwrap_or(true);
    let here = Here { merge: one.merge_id.clone(), is_held: one.merged_into.is_none() || one.followed };
    if here.is_held {
        one.waiting = None;
        again(tx, &mut one, coming.contact.shown.grants, coming.requests, coming.relations)?;
        call(tx, &one.core_id)?;
        // What the machine before was to ask is asked from here.
        machines::settle(tx)?;
    } else {
        relations::check_more(tx, held, coming.relations.iter().flatten().map(|touch| &*touch.id))?;
        let since = one.waiting.map_or(tx.now, |waiting| waiting.since);
        one.waiting = Some(Waiting::new(&coming, since, tx.now));
    }
    all.push(one);
    keep(tx, all)?;
    Ok(here)
}

/// The other machine says what is of the contact there. Something of it may have changed since it said so before.
fn again(
    tx: &mut Tx,
    one: &mut Taken,
    grants: Vec<Grant>,
    requests: Vec<Kept>,
    relations: Option<Vec<Touch>>,
) -> Result<()> {
    let Some(known) = find(tx, &one.core_id)? else { return Ok(()) };
    machines::adopt(tx, &known, requests)?;
    if let Some(mut handed) = relations {
        // Those that are left out ended there meanwhile. One that ended here since stays so.
        let (left, over): (Vec<_>, Vec<_>) =
            mem::take(&mut one.relation_ids).into_iter().partition(|id| handed.iter().any(|touch| touch.id == *id));
        relations::over(tx, &known.core_id, &over)?;
        handed.retain(|touch| !left.contains(&touch.id));
        one.relation_ids = [left, relations::take(tx, &known, handed)?].concat();
    }
    let before = mem::replace(&mut one.grants, grants);
    if before == one.grants {
        return Ok(());
    }
    change(tx, &known.core_id, |known| {
        known.grants = open(mem::take(&mut known.grants), &before, &one.grants);
        known.sync_pending += 1;
        Ok(())
    })?;
    reach::shut(tx, &known.core_id, CLOSED)
}

/// What is open to it here, now that the other machine says `handed` and said `before` then.
fn open(here: Vec<Grant>, before: &[Grant], handed: &[Grant]) -> Vec<Grant> {
    let (as_handed, mut now): (Vec<_>, Vec<_>) = here.into_iter().partition(|grant| before.contains(grant));
    for grant in handed {
        let is_it = |other: &Grant| (&other.machine, &other.project_id) == (&grant.machine, &grant.project_id);
        // The owner may have closed it here since. One opened again there has another time.
        let is_same = |other: &Grant| is_it(other) && other.granted_at == grant.granted_at;
        let is_closed = before.iter().any(is_same) && !as_handed.iter().any(is_it);
        if !is_closed && !now.iter().any(is_it) {
            now.push(grant.clone());
        }
    }
    now
}

/// The owner removed the contact at the machine that handed it over. It goes here too, or what came with it does.
pub fn take_back(tx: &mut Tx, from: &Member, id: &str, admission: Time) -> Result<()> {
    let mut all: Vec<Taken> = tx.document(TAKEN)?;
    let is_it = |one: &Taken| (&*one.core_id, &one.from, one.admission) == (id, &from.card.core_id, admission);
    let Some(place) = all.iter().position(is_it) else { return Ok(()) };
    let mut one = all.remove(place);
    keep(tx, all)?;
    let Some(held) = find(tx, id)?.filter(|held| one.is(held, &from.card.core_id, admission)) else { return Ok(()) };
    if one.merged_into.is_some() {
        return again(tx, &mut one, vec![], vec![], Some(vec![]));
    }
    log!(Info, "contacts: {} removed {}, who came from there: they go here too", from.card.name, held.name);
    edit::remove(tx, ContactParams { core_id: id.into() }).map(drop)
}

#[derive(Deserialize)]
struct Named {
    id: String,
}

/// Whether something that a contact says waits here. When it speaks of what only the other machine told, it takes both
/// for one.
pub fn waits(app: &'static App, from: &Known, operation: &str, said: &str) -> Result<bool> {
    let is_letter = [Deliver::NAME, Stands::NAME].contains(&operation);
    let is_named = [Answer::NAME, Cancel::NAME, Relation::NAME].contains(&operation);
    let is_it =
        |one: &Taken| one.waiting.is_some() && one.core_id == from.core_id && one.merged_into == Some(from.added_at);
    if from.through.is_some()
        || !(is_letter || is_named)
        || !app.read(|view| Ok(view.document::<Vec<Taken>>(TAKEN)?.iter().any(is_it)))?
    {
        return Ok(false);
    }
    let id = serde_json::from_str::<Named>(said).map(|named| named.id).unwrap_or_default();
    app.write(|tx| {
        let (mut all, mut waits): (Vec<Taken>, _) = (tx.document(TAKEN)?, false);
        for one in all.iter_mut().filter(|one| is_it(one)) {
            let Some(waiting) = one.waiting.as_ref().filter(|_| group::member(tx, &one.from).is_ok()) else { continue };
            if is_letter || waiting.is_about(operation, &id) {
                waits |= waiting.holds(from, tx.now);
                one.followed |= !is_letter;
            }
        }
        keep(tx, all)?;
        Ok(waits)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_closed_here_stays_closed_until_it_is_opened_again() {
        let grant = |project: &str, at| Grant {
            project_id: project.into(),
            read_threads: false,
            granted_at: Time(at),
            machine: None,
            name: None,
        };
        let handed = [grant("alpha", 1), grant("beta", 1)];
        // Closed here, it is said again as it was.
        let here = open(vec![handed[1].clone()], &handed, &handed);
        assert_eq!(here, [handed[1].clone()]);
        // The owner opened it again there.
        let anew = [grant("alpha", 2), handed[1].clone()];
        assert_eq!(open(here, &handed, &anew), anew);
        // Closed there, it is so here. What was opened here stays.
        let own = grant("gamma", 3);
        assert_eq!(open(vec![handed[0].clone(), own.clone()], &handed, &[]), [own]);
    }
}
