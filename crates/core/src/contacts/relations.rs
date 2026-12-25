//! Two conversations in touch: one here, one of a contact. Each writes to the other for as long as it lasts, whatever
//! is opened. Nothing but letters goes between them, and whoever ends it tells the other side.

use super::{Known, call, follow::Way, machines, offer::Touch, own_face, reach};
use crate::{
    App,
    error::{Error, Result, refuse},
    order,
    store::{Db, Tx},
    team::far::dashed,
    token,
    words::start,
};
use api::{
    DONE, Done, ThreadId,
    contacts::{Destination, IdParams, Near, Relation},
    letters::{Correspondent, End},
};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashSet},
};

pub const DOCUMENT: &str = "contacts:relations";
/// Those that ended here and that the contact has yet to hear of, by contact.
pub const ENDED: &str = "contacts:relations-ended";
/// How many there are with one contact at most.
const MOST: usize = 64;

/// What one side says to the other of one of them.
#[derive(Serialize, Deserialize)]
pub struct Told {
    pub id: String,
    pub ended: bool,
}

pub fn all(db: &Db) -> Result<Vec<Relation>> {
    db.document(DOCUMENT)
}

pub fn between(db: &Db, contact: &str, local: &End, remote: &End) -> Result<Option<Relation>> {
    let is_it =
        |one: &Relation| one.core_id == contact && one.local.thread_id == *local && one.remote.thread_id == *remote;
    Ok(all(db)?.into_iter().find(is_it))
}

fn keep(tx: &mut Tx, mut relations: Vec<Relation>) -> Result<()> {
    order::by_key(&mut relations, |relation| Reverse(relation.created_at));
    tx.put_document(DOCUMENT, &relations)?;
    super::changed(tx);
    Ok(())
}

/// Puts two in touch, unless they are already. The side that accepted named it, if it was not this one.
pub fn add(
    tx: &mut Tx,
    contact: &Known,
    id: Option<String>,
    local: Near,
    remote: Correspondent,
    request_id: String,
) -> Result<Relation> {
    if let Some(same) = between(tx, &contact.core_id, &local.thread_id, &remote.thread_id)? {
        return Ok(same);
    }
    let mut relations = all(tx)?;
    let theirs = relations.iter().filter(|other| other.core_id == contact.core_id).count();
    check_room(theirs + 1, &contact.name)?;
    let relation = Relation {
        id: id.unwrap_or_else(|| token::id::<24>("crel_")),
        core_id: contact.core_id.clone(),
        contact: contact.name.clone(),
        local: Near { title: start(&local.title, 200), ..local },
        remote,
        request_id,
        created_at: tx.now,
    };
    relations.push(relation.clone());
    keep(tx, relations)?;
    Ok(relation)
}

/// Whether there may be that many with one contact.
pub fn check_room(count: usize, contact: &str) -> Result<()> {
    if count > MOST {
        refuse!("at most {MOST} relations with {contact}; cut one first with boite contacts cut");
    }
    Ok(())
}

/// The same for some that come from another machine of the group, with those that are here.
pub fn check_more<'a>(db: &Db, contact: &Known, ids: impl Iterator<Item = &'a str>) -> Result<()> {
    let theirs = all(db)?.into_iter().filter(|one| one.core_id == contact.core_id);
    let mut names: HashSet<String> = theirs.map(|one| one.id).collect();
    names.extend(ids.map(str::to_string));
    check_room(names.len(), &contact.name)
}

/// Those that come with a contact from another machine of the group. Gives the names of the ones that were not here.
pub fn take(tx: &mut Tx, contact: &Known, handed: Vec<Touch>) -> Result<Vec<String>> {
    let handed = machines::wanted(tx, &contact.core_id, handed)?;
    let (mut relations, mut taken) = (all(tx)?, vec![]);
    for Touch { id, local, remote, request_id, .. } in handed {
        let is_same = |one: &Relation| one.core_id == contact.core_id && one.id == id;
        if relations.iter().any(is_same) {
            continue;
        }
        taken.push(id.clone());
        let (core_id, name, created_at) = (contact.core_id.clone(), contact.name.clone(), tx.now);
        relations.push(Relation { id, core_id, contact: name, local, remote, request_id, created_at });
    }
    if !taken.is_empty() {
        keep(tx, relations)?;
    }
    Ok(taken)
}

/// The contact went to another machine of the group, with its relations. What came by them stays.
pub fn hand_over(tx: &mut Tx, contact: &str) -> Result<()> {
    let mut relations = all(tx)?;
    relations.retain(|one| one.core_id != contact);
    keep(tx, relations)?;
    let mut ended: BTreeMap<String, Vec<String>> = tx.document(ENDED)?;
    ended.remove(contact);
    tx.put_document(ENDED, &ended)
}

/// Whether the contact hears that they ended.
#[derive(Clone, Copy, PartialEq)]
enum Says {
    So,
    Nothing,
}

/// Ends those that `is_one` says. A letter that only came by one of them goes back, with `why`.
fn end(tx: &mut Tx, why: &str, says: Says, is_one: impl Fn(&Relation) -> bool) -> Result<usize> {
    let (ended, left): (Vec<_>, Vec<_>) = all(tx)?.into_iter().partition(is_one);
    if ended.is_empty() {
        return Ok(0);
    }
    keep(tx, left)?;
    for relation in ended.iter().filter(|_| says == Says::So) {
        withdraw(tx, &relation.core_id, &relation.id)?;
    }
    for contact in ended.iter().map(|relation| &relation.core_id).collect::<HashSet<_>>() {
        reach::shut(tx, contact, why)?;
    }
    Ok(ended.len())
}

/// The mochi of the contacts ends some. Gives how many.
pub fn cut_off(tx: &mut Tx, why: &str, is_one: impl Fn(&Relation) -> bool) -> Result<usize> {
    end(tx, why, Says::So, is_one)
}

/// The contact is to hear that one ended, whether or not it ever began here.
pub fn withdraw(tx: &mut Tx, contact: &str, id: &str) -> Result<()> {
    let mut ended: BTreeMap<String, Vec<String>> = tx.document(ENDED)?;
    let theirs = ended.entry(contact.into()).or_default();
    if !theirs.iter().any(|other| other == id) {
        theirs.push(id.into());
    }
    let more = theirs.len().saturating_sub(MOST);
    theirs.drain(..more);
    tx.put_document(ENDED, &ended)?;
    call(tx, contact)
}

pub fn untold(db: &Db, contact: &str) -> Result<Vec<String>> {
    Ok(db.document::<BTreeMap<String, Vec<String>>>(ENDED)?.remove(contact).unwrap_or_default())
}

pub fn told(tx: &mut Tx, contact: &str, id: &str) -> Result<()> {
    let mut ended: BTreeMap<String, Vec<String>> = tx.document(ENDED)?;
    if let Some(theirs) = ended.get_mut(contact) {
        theirs.retain(|other| other != id);
    }
    ended.retain(|_, theirs| !theirs.is_empty());
    tx.put_document(ENDED, &ended)
}

/// The owner ends one.
pub fn cut(tx: &mut Tx, IdParams { id }: IdParams) -> Result<Done> {
    let own = own_face(tx)?;
    if end(tx, &format!("Relation ended by {own}"), Says::So, |one| one.id == id)? > 0 {
        return Ok(DONE);
    }
    Err(Error::Invalid("id: expected a relation; see the Contacts page".into()))
}

/// Those ended at the machine that a contact came from.
pub fn over(tx: &mut Tx, contact: &str, ids: &[String]) -> Result<()> {
    let own = own_face(tx)?;
    let is_it = |one: &Relation| one.core_id == contact && ids.contains(&one.id);
    end(tx, &format!("Relation ended by {own}"), Says::So, is_it).map(drop)
}

/// The contact ended one.
pub async fn ended(app: &'static App, from: Known, Told { id, ended }: Told) -> Result<super::sync::Heard> {
    if id.len() > 100 || !ended {
        return Err(Error::Invalid("relation: expected { id, ended: true }".into()));
    }
    app.write(|tx| {
        let why = format!("Relation ended by {}", from.name);
        end(tx, &why, Says::Nothing, |one| one.core_id == from.core_id && one.id == id)
    })?;
    Ok(super::sync::Heard { ok: true })
}

/// Nobody answers in a conversation any more.
pub fn left(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    end(tx, "The thread in relation was archived", Says::So, |one| one.local.thread_id == thread).map(drop)
}

/// The contact is gone, and is told nothing.
pub fn forget(tx: &mut Tx, contact: &str) -> Result<()> {
    let mut untold: BTreeMap<String, Vec<String>> = tx.document(ENDED)?;
    if untold.remove(contact).is_some() {
        tx.put_document(ENDED, &untold)?;
    }
    end(tx, "Contact removed", Says::Nothing, |one| one.core_id == contact).map(drop)
}

/// The owner calls it something else, and its conversations have that in their address.
pub fn rename(tx: &mut Tx, contact: &str, name: &str) -> Result<()> {
    let mut relations = all(tx)?;
    let theirs = relations.iter_mut().filter(|one| one.core_id == contact && one.contact != name);
    if theirs.map(|one| one.contact = name.into()).count() > 0 {
        keep(tx, relations)?;
    }
    Ok(())
}

/// The contact is reached at another machine, and so are its conversations.
pub fn follow(tx: &mut Tx, way: &Way) -> Result<()> {
    let mut relations = all(tx)?;
    for one in relations.iter_mut().filter(|one| one.core_id == way.from) {
        (one.core_id, one.contact) = (way.to.into(), way.name.into());
        way.correspondent(&mut one.remote)?;
    }
    keep(tx, relations)?;
    let mut ended: BTreeMap<String, Vec<String>> = tx.document(ENDED)?;
    if let Some(theirs) = ended.remove(way.from) {
        ended.entry(way.to.into()).or_default().extend(theirs);
        tx.put_document(ENDED, &ended)?;
    }
    Ok(())
}

/// Where a conversation may write to at once at a contact.
pub fn destinations(db: &Db, thread: ThreadId, known: &Known) -> Result<Vec<Destination>> {
    let is_theirs = |one: &Relation| one.core_id == known.core_id && one.local.thread_id == thread;
    let theirs = all(db)?.into_iter().filter(is_theirs);
    let destination = |one: Relation| Destination {
        address: format!("{}/{}", dashed(&known.name), one.remote.thread_id),
        title: one.remote.title,
    };
    Ok(theirs.map(destination).collect())
}
