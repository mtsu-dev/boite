//! The side of the home, where the [Operator](crate::contacts::operator) is.

use super::{LONG, Relay, asks::limit, is_ours, listener};
use crate::{
    contacts::{
        answers::check_name,
        find,
        machines::{Filed, Hand, ask, home_id},
        operator, relations, repository,
        requests::{self, Kept, all, edit, say},
        route::{Aim, Asked, needed},
        tier,
    },
    error::{Error, Result, log, refuse},
    group::{self, Member, ask as machines},
    store::Tx,
};
use api::{
    Time,
    contacts::{AskParams, Direction, Outcome, Relation, Request, Stage},
    letters::{Correspondent, Mode},
    talk::Contact,
};
use serde::{Deserialize, Serialize};

/// What was taken back before it came here: it is not filed when it does.
pub const WITHDRAWN: &str = "contacts:withdrawn-asks";
const KEPT: usize = 256;
/// How many conversations of a project go with an answer.
const NAMED: usize = 20;

#[derive(Serialize, Deserialize)]
pub struct Withdrawn {
    pub from: String,
    pub id: String,
    pub at: Time,
}

/// An agent of another machine asks: this one files it as its own would be, once.
pub fn file(tx: &mut Tx, member: &Member, asked: Asked) -> Result<Filed> {
    let Asked { id, from, text, contact, target, want, git_remote, .. } = asked;
    let (id, text) = (needed(id, "ask.id")?, needed(text, "ask.text")?);
    check_name("route.ask.id", &id)?;
    let from = theirs(member, needed(from, "ask.from")?)?;
    if withdrawals(tx)?.iter().any(|one| one.from == from.core_id && one.id == id) {
        return Ok(Filed { id: Some(id), status: Some(Outcome::Cancelled), ..Filed::default() });
    }
    let later = Filed { retry: true, ..Filed::default() };
    if home_id(tx)?.as_ref() != Some(&tx.app.keys.id) {
        return Ok(later);
    }
    let known = all(tx)?.into_iter().find(|one| one.shown.direction == Direction::Out && one.shown.id == id);
    let request = if let Some(known) = known {
        let asker = &known.shown.from;
        if (&asker.core_id, &asker.thread_id) != (&from.core_id, &from.thread_id) {
            refuse!("route.ask.id: already the id of another request");
        }
        known.view(tx)?
    } else {
        tier::check_heard(tx, None, from.agent.as_deref())?;
        if operator::living(tx)?.is_none() {
            return Ok(later);
        }
        let Some(thread_id) = from.thread_id.thread() else {
            return Err(Error::Invalid("agent: invalid remote contact".into()));
        };
        let git_remote = git_remote.map(|remote| repository::checked(&remote, "route.ask.gitRemote")).transpose()?;
        let named = |target| match target {
            Aim::Named(target) => Ok(target),
            Aim::Known(_) => Err(Error::Invalid("target: expected <contact>/<thread-id>".into())),
        };
        let target = target.map(named).transpose()?;
        requests::file(tx, AskParams { thread_id, contact, text, target, want }, from, git_remote, id)?
    };
    let Request { id, core_id, contact, stage, status, .. } = request;
    let (id, core_id, contact, status) = (Some(id), Some(core_id), Some(contact), Some(status));
    Ok(Filed { id, core_id, contact, stage, status, retry: false })
}

/// Who another machine says is there, with no more words than a card has.
pub fn theirs(member: &Member, there: Correspondent) -> Result<Correspondent> {
    let is_named = (1..=200).contains(&there.title.trim().chars().count());
    if there.core_id != member.card.core_id || !is_named || there.mode == Mode::Off {
        return Err(Error::Invalid("agent: invalid remote contact".into()));
    }
    let short = |text: Option<String>| text.filter(|text| text.chars().count() <= 200);
    let (project, agent, branch) = (short(there.project), short(there.agent), short(there.branch));
    let resources = if there.resources.chars().count() <= 500 { there.resources } else { String::new() };
    Ok(Correspondent { machine: member.card.name.clone(), project, agent, branch, resources, ..there })
}

/// The machine whose agent asked, or that had this one ask, is to hear what became of it.
pub fn tell_asker(tx: &mut Tx, request: &Kept, threads: &[Contact]) -> Result<()> {
    let member = listener(request);
    if group::member(tx, member).is_err() {
        return Ok(());
    }
    edit(tx, &request.shown.id, |request| {
        request.relay.pending_member = true;
        request.relay.threads = threads.iter().take(NAMED).cloned().collect();
    })?;
    group::call(tx, member)
}

/// The Operator sent it on. That is told once: what becomes of it says so too.
pub fn tell_forward(tx: &mut Tx, request: &Request) -> Result<()> {
    if is_ours(tx.app, request) {
        return Ok(());
    }
    let Ok(member) = group::member(tx, &request.from.core_id) else { return Ok(()) };
    let hand = Hand::Forwarded { id: request.id.clone(), contact: request.contact.clone() };
    tx.then(move |app| {
        host::task::spawn(async move {
            if let Err(error) = ask::<machines::ContactHand>(app, &member, &hand).await {
                log!(Info, "contacts: {} does not know who is asked: {error:?}", member.card.name);
            }
        });
    });
    Ok(())
}

pub fn withdrawals(tx: &Tx) -> Result<Vec<Withdrawn>> {
    let mut all: Vec<Withdrawn> = tx.document(WITHDRAWN)?;
    all.retain(|one| tx.now < one.at + LONG);
    Ok(all)
}

/// The machine whose agent asked wants it no more, or the home that had this one ask: here, and at whoever has it next.
pub fn withdrawn(tx: &mut Tx, from: &Member, id: &str) -> Result<()> {
    check_name("hand.id", id)?;
    let member = &from.card.core_id;
    let is_it = |one: &Kept| one.shown.id == id && one.shown.direction == Direction::Out && listener(one) == member;
    let Some(before) = all(tx)?.into_iter().find(is_it) else {
        let mut withdrawn = withdrawals(tx)?;
        withdrawn.retain(|one| one.from != *member || one.id != id);
        withdrawn.push(Withdrawn { from: member.clone(), id: id.into(), at: tx.now });
        let more = withdrawn.len().saturating_sub(KEPT);
        return tx.put_document(WITHDRAWN, &withdrawn.split_off(more));
    };
    let Request { status, stage, core_id, relation, .. } = before.shown;
    if !matches!(status, Outcome::Pending | Outcome::Accepted) {
        return Ok(());
    }
    let is_held = before.relay.holder.is_some();
    let holder = before.relay.holder.filter(|holder| holder != member);
    let (now, known, next) = (tx.now, find(tx, &core_id)?.filter(|_| !is_held), holder.clone());
    edit(tx, id, |request| {
        let shown = &mut request.shown;
        (shown.status, shown.decided_at, shown.stage, shown.relation) = (Outcome::Cancelled, Some(now), None, None);
        request.pending_cancel = known.is_some() && status == Outcome::Pending && stage != Some(Stage::Bot);
        let Relay { holder, asked_by, .. } = std::mem::take(&mut request.relay);
        let cancel_to = next.into_iter().collect();
        (request.pending_send, request.relay) = (false, Relay { holder, asked_by, cancel_to, ..Relay::default() });
    })?;
    if let Some(holder) = holder {
        limit(tx)?;
        group::call(tx, &holder)?;
    }
    if let Some(known) = &known {
        say(tx, known)?;
    }
    let is_over = known.is_some() && status == Outcome::Accepted;
    let Some(relation) = relation.filter(|_| is_over) else { return Ok(()) };
    let is_its = |one: &Relation| one.id == relation.id && one.request_id == id;
    relations::cut_off(tx, "The request that made this relation was withdrawn", is_its).map(drop)
}
