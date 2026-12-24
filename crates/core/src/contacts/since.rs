//! What became of the contacts in the Boite before this one, for whoever went back to it for a while. A contact is as
//! it was left there if it was changed there, and what the two wrote meanwhile comes after what is here.

use super::{
    Former, Known, MOST, SETTINGS, barred, changed, copies, edit, elsewhere, find, flags, follow, former::Said, free,
    funnel, handing, handover, invite, keep, knows, list, machines, mailboxes, operator, reach, relations, requests,
    taken,
};
use crate::{
    error::{Result, log},
    import::{Kind, Since},
    store::Tx,
};
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};

/// The rows of the projects that were closed to a contact, each with a list of the two in its name.
const CLOSED: &str = "contact-policy-revoked:";

/// Brings in what moved there. Of the messages, those after the number `last` are new. Whether somebody came.
pub fn follow_up(tx: &mut Tx, former: Former, since: &Since, last: i64) -> Result<bool> {
    let closed = since.of(Kind::Row, CLOSED).filter_map(|pair| serde_json::from_str::<(String, String)>(pair).ok());
    let (closed, opened): (Vec<_>, Vec<_>) = closed.partition(|pair| former.barred.contains(pair));
    opened.iter().try_for_each(|(contact, project)| barred::lift(tx, contact, project))?;
    let came = people(tx, &former.contacts, since)?;
    closed.iter().try_for_each(|(contact, project)| barred::bar(tx, contact, project))?;
    documents(tx, &former, since)?;
    messages(tx, former.messages, &former.operator, &came, last)?;
    mailboxes::hear(tx, former.answers)?;
    copies::settle(tx)?;
    requests::late(tx)?;
    changed(tx);
    Ok(!came.is_empty())
}

/// The contacts themselves. Gives those that were none here.
fn people(tx: &mut Tx, there: &[Known], since: &Since) -> Result<HashSet<String>> {
    for id in since.gone(Kind::Contact) {
        // Whether the other machines of the group are to let go of it too, that Boite wrote down by itself.
        if find(tx, id)?.is_some() {
            edit::forget(tx, id)?;
        }
    }
    let mut came = HashSet::new();
    for known in there.iter().filter(|known| since.has(Kind::Contact, &known.core_id)) {
        let (id, mut list) = (&known.core_id, list(tx)?);
        let at = list.iter().position(|here| here.core_id == *id);
        let before = at.map(|at| list.remove(at));
        if list.len() >= MOST {
            log!("import: a contact stays there: this machine has {MOST}");
            continue;
        }
        let mut known = barred::less(tx, known.clone())?;
        known.name = free(&list, &known.name);
        known.sync_pending += 1;
        let name = known.name.clone();
        let is_open = |project: &str| known.grants.iter().any(|grant| grant.project_id == project);
        let grants = before.iter().flat_map(|before| &before.grants).filter(|grant| grant.machine.is_none());
        let closed: Vec<String> =
            grants.filter(|grant| !is_open(&grant.project_id)).map(|grant| grant.project_id.clone()).collect();
        list.insert(at.unwrap_or(list.len()), known);
        keep(tx, &list)?;
        if !closed.is_empty() {
            reach::leave(tx, id, |project| closed.iter().any(|closed| closed == project))?;
            reach::shut(tx, id, copies::CLOSED)?;
        }
        match before {
            None => drop(came.insert(id.clone())),
            Some(before) if before.name != name => {
                relations::rename(tx, id, &name)?;
                requests::rename(tx, id, &name)?;
            }
            Some(_) => {}
        }
    }
    // Where it answers undoes nothing that was done with it here.
    let (moved, mut list) = (since.of(Kind::Between, "contacts/").collect::<HashSet<_>>(), list(tx)?);
    for there in there.iter().filter(|there| moved.contains(&*there.core_id)) {
        if let Some(here) = list.iter_mut().find(|here| here.core_id == there.core_id && here.role == there.role) {
            (here.url, here.lan, here.announced) = (there.url.clone(), there.lan, there.announced.clone());
        }
    }
    keep(tx, &list)?;
    Ok(came)
}

/// What is between them and the person, and between the machines that have them.
fn documents(tx: &mut Tx, former: &Former, since: &Since) -> Result<()> {
    let operator = &former.operator;
    lay(tx, SETTINGS, &former.settings, since)?;
    lay(tx, funnel::DOCUMENT, &former.funnel, since)?;
    lay(tx, copies::DOCUMENT, &former.copies, since)?;
    lay(tx, elsewhere::DOCUMENT, &former.held, since)?;
    lay(tx, handover::COMING, &former.coming, since)?;
    lay(tx, taken::TAKEN, &former.taken, since)?;
    lay(tx, handing::CALLED_OFF, &former.called_off, since)?;
    lay(tx, follow::RECEIPTS, &former.receipts, since)?;
    lay(tx, machines::AWAY, &operator.away, since)?;
    lay(tx, machines::COMING, &operator.coming, since)?;
    lay(tx, machines::WITHDRAWN, &operator.withdrawn, since)?;

    blend(tx, requests::DOCUMENT, &former.requests, since)?;
    blend(tx, relations::DOCUMENT, &former.relations, since)?;
    blend(tx, relations::ENDED, &former.ended, since)?;
    blend(tx, flags::DOCUMENT, &former.flags, since)?;
    blend(tx, reach::RECENT, &former.recent, since)?;
    blend(tx, mailboxes::DOCUMENT, &former.mailboxes, since)?;
    blend(tx, operator::CARDS, &operator.cards, since)?;
    if blend(tx, invite::DOCUMENT, &former.invitations, since)? {
        let open = tx.document(invite::DOCUMENT)?;
        invite::keep(tx, &open)?;
    }
    Ok(())
}

/// Takes one that comes in whole. They have the names here that they have there.
fn lay(tx: &mut Tx, row: &str, there: &impl Serialize, since: &Since) -> Result<()> {
    if since.has(Kind::Row, row) { tx.put_document(row, there) } else { Ok(()) }
}

/// The same for a list, or for a map: each thing by itself. Whether there was any. What is of somebody who was removed
/// here is for nobody.
fn blend(tx: &mut Tx, row: &str, there: &impl Serialize, since: &Since) -> Result<bool> {
    let start = format!("{row}/");
    let moved: HashSet<&str> = since.of(Kind::Between, &start).collect();
    if moved.is_empty() {
        return Ok(false);
    }
    let id = |one: &Value| one["id"].as_str().unwrap_or_default().to_string();
    match serde_json::to_value(there)? {
        Value::Object(there) => {
            let mut here = tx.document::<Map<String, Value>>(row)?;
            here.retain(|name, _| !moved.contains(&**name));
            here.extend(there.into_iter().filter(|(name, _)| moved.contains(&**name)));
            tx.put_document(row, &here)?;
        }
        Value::Array(mut there) => {
            there.retain(|one| moved.contains(&*id(one)));
            let mut here = tx.document::<Vec<Value>>(row)?;
            here.retain(|one| !moved.contains(&*id(one)) || there.iter().any(|other| id(other) == id(one)));
            for one in there {
                if let Some(of) = one["coreId"].as_str()
                    && !knows(tx, of)?
                {
                    continue;
                }
                match here.iter_mut().find(|known| id(known) == id(&one)) {
                    Some(known) => *known = one,
                    None => here.push(one),
                }
            }
            tx.put_document(row, &here)?;
        }
        _ => {}
    }
    Ok(true)
}

/// What the two wrote. A message that both know was read, and heard by the Operator, once it was so on either side.
fn messages(
    tx: &mut Tx,
    said: Vec<Said>,
    operator: &operator::Former,
    came: &HashSet<String>,
    last: i64,
) -> Result<()> {
    let people: HashSet<String> = list(tx)?.iter().map(|known| known.core_id.clone()).collect();
    let waiting: HashSet<i64> = operator.waiting.iter().copied().collect();
    let mut numbers = HashMap::new();
    for Said(there, peer, id, direction, text, at, status, unread, chat) in said {
        let sql = "SELECT seq FROM contact_messages WHERE peer = ?1 AND direction = ?2 AND id = ?3";
        let known = tx.one::<i64>(sql, (&peer, &direction, &id))?;
        let is_new = known.is_none();
        let here = if let Some(here) = known {
            let sql = "UPDATE contact_messages SET unread = unread AND ?2,
                status = iif(status IN ('pending', 'sending') AND ?3 <> 'pending', ?3, status) WHERE seq = ?1";
            tx.execute(sql, (here, unread, status))?;
            here
        } else {
            // One of before that is not here went with its contact, whom the person removed here.
            if !people.contains(&peer) || there <= last && !came.contains(&peer) {
                continue;
            }
            let sql = "INSERT INTO contact_messages (peer, id, direction, text, at, status, unread, chat)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)";
            tx.insert(sql, (peer, id, direction, text, at, status, unread, chat))?
        };
        match (waiting.contains(&there), is_new) {
            (true, true) => tx.execute("INSERT OR IGNORE INTO contact_chat_wakes VALUES (?1)", [here])?,
            (false, false) => tx.execute("DELETE FROM contact_chat_wakes WHERE seq = ?1", [here])?,
            _ => 0,
        };
        numbers.insert(there, here);
    }
    operator::did(tx, &operator.work, |there| numbers.get(&there).copied())
}
