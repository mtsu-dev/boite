//! What one side tells the other of an association, each thing once and in order, and what it asks about one. What goes
//! through another machine of the group waits for that one.

use super::{Asking, Kept, actor, get, known, list_all, reached, work};
use crate::{
    App,
    contacts::{ask::ask as ask_contact, operations, tell::AGAIN},
    error::{Error, Result, log},
    store::{Db, Tx, View},
    words,
};
use api::{
    RequestId, Time,
    contacts::Link,
    shared::{Actor, Asked, Place, Route, State},
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashSet};

/// The machine that a waiting thing goes through, in SQL.
const OWNER: &str = "data ->> '$.route.source.ownerCoreId'";

/// The start of what is asked about one.
pub fn asked(kept: &Kept, method: &str) -> Asked {
    Asked {
        method: method.into(),
        request_id: RequestId::new().to_string(),
        project: None,
        shared_project_id: Some(kept.shared.id.clone()),
        accept: None,
        grant_revision: None,
        source: None,
        params: None,
        route: Some(Route { source: kept.local().clone(), target: kept.remote().clone() }),
    }
}

/// What the owner here says of its own side.
pub fn said(kept: &Kept, method: &str, params: Value) -> Asked {
    let source = Some(Actor::Human { project: kept.local().clone() });
    Asked { grant_revision: Some(kept.had().revision), source, params: Some(params), ..asked(kept, method) }
}

/// The other side is to hear this, after all that it did not hear yet.
pub fn add(tx: &mut Tx, kept: &Kept, asked: &Asked) -> Result<()> {
    put(tx, kept, asked)?;
    kept.call(tx)
}

/// The same, for when it is linked again by itself.
pub fn put(tx: &mut Tx, kept: &Kept, asked: &Asked) -> Result<()> {
    let sql = "INSERT INTO shared_queue (contact, data) VALUES (?1, ?2)";
    tx.execute(sql, (&kept.contact, serde_json::to_string(asked)?)).map(drop)
}

/// The other side is to hear nothing more of an association.
pub fn forget(tx: &mut Tx, id: &str) -> Result<()> {
    let sql = "DELETE FROM shared_queue WHERE coalesce(data ->> 'sharedProjectId', data ->> '$.project.id') = ?1";
    tx.execute(sql, [id]).map(drop)
}

/// What it may do here changed.
pub fn add_access(tx: &mut Tx, kept: &Kept) -> Result<()> {
    add(tx, kept, &said(kept, "access", json!({ "access": kept.given() })))
}

fn next(view: &View, contact: &str, owner: &str) -> Result<Option<(i64, Asked)>> {
    let sql = format!("SELECT seq, data FROM shared_queue WHERE contact = ?1 AND {OWNER} = ?2 ORDER BY seq LIMIT 1");
    let found = view.all(&sql, [contact, owner], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))?;
    let Some((seq, data)) = found.into_iter().next() else { return Ok(None) };
    Ok(Some((seq, serde_json::from_str(&data)?)))
}

/// Tells and asks a contact all that waits for it at the machine `owner`, which is linked to it. Whether it heard the
/// last of it.
pub async fn flush(app: &'static App, contact: &str, owner: &str) -> Result<bool> {
    let _turn = app.contacts.shared.telling.lock(format!("{contact} {owner}")).await;
    Ok(tell(app, contact, owner).await? && work::flush(app, contact, owner).await?)
}

async fn tell(app: &'static App, contact: &str, owner: &str) -> Result<bool> {
    while let Some((seq, asked)) = app.read(|view| next(view, contact, owner))? {
        let local = asked.route.as_ref().map(|route| &route.source);
        let known = app.read(|view| local.map_or(Ok(None), |local| reached(view, local, contact)))?;
        let Some(known) = known else { return Ok(true) };
        let refusal = match ask_contact::<operations::Project>(app, &known, &asked).await {
            Ok(_) => None,
            Err(Error::Refused(why)) => Some(why),
            Err(Error::Unavailable(_)) => return Ok(false),
            Err(error) => return Err(error),
        };
        app.write(|tx| {
            if let Some(why) = refusal {
                log!("contacts: {} does not take what an association became: {why}", known.name);
                declined(tx, &asked)?;
            }
            tx.execute("DELETE FROM shared_queue WHERE seq = ?1", [seq]).map(drop)
        })?;
    }
    Ok(true)
}

/// The contacts that are to hear something of an association by `machine`, and whether they are there.
fn waiting(db: &Db, app: &App, machine: &str) -> Result<BTreeSet<(String, bool)>> {
    let mut waiting = BTreeSet::new();
    for kept in list_all(db)?.into_iter().filter(|kept| kept.local().owner_core_id == machine) {
        let sql = format!("SELECT 1 FROM shared_queue WHERE contact = ?1 AND {OWNER} = ?2 LIMIT 1");
        let is_told = db.one::<i64>(&sql, [&*kept.contact, machine])?.is_none();
        if (!is_told || work::waits(db, &kept)?)
            && let Some(known) = kept.known(db)?
        {
            waiting.insert((kept.contact, super::super::shown(app, db, &known)?.link == Link::Connected));
        }
    }
    Ok(waiting)
}

/// How a contact is named among the letters that a machine was asked about.
fn name(contact: &str) -> String {
    format!("shared:{contact}")
}

/// Tells the contacts that a machine of the group is linked to what waits for them. Gives the names of those that did
/// not hear all of it.
pub async fn hand_over(app: &'static App, machine: &str) -> Result<HashSet<String>> {
    let mut asked = HashSet::new();
    for (contact, _) in app.read(|view| waiting(view, app, machine))? {
        if !flush(app, &contact, machine).await? {
            asked.insert(name(&contact));
        }
    }
    Ok(asked)
}

/// When to go to that machine again for those. It says itself when one is there again that was not.
pub fn again(tx: &Tx, machine: &str, asked: &HashSet<String>) -> Result<Option<Time>> {
    let waiting = waiting(tx, tx.app, machine)?.into_iter();
    let next = waiting.filter_map(|(contact, is_there)| match asked.contains(&name(&contact)) {
        true => is_there.then(|| tx.now + AGAIN),
        false => Some(tx.now),
    });
    Ok(next.min())
}

/// A contact that another machine of the group is linked to is there again.
pub fn came_back(tx: &mut Tx, contact: &str) -> Result<()> {
    let through = |kept: &Kept| kept.contact == contact && kept.local().owner_core_id != tx.app.keys.id;
    let through = list_all(tx)?.into_iter().filter(through).collect::<Vec<_>>();
    if !through.is_empty() {
        let contact = contact.to_owned();
        tx.then(move |app| super::linked(app, &contact));
    }
    through.iter().try_for_each(|kept| kept.call(tx))
}

/// Nothing waits any more for somebody who is no contact where it would go.
pub fn sweep(tx: &mut Tx) -> Result<()> {
    let sql = format!("SELECT DISTINCT contact, {OWNER} FROM shared_queue");
    for (contact, owner) in tx.all(&sql, [], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))? {
        let local = Place { owner_core_id: owner, core_id: tx.app.keys.id.clone(), project_id: String::new() };
        if reached(tx, &local, &contact)?.is_none() {
            let sql = format!("DELETE FROM shared_queue WHERE contact = ?1 AND {OWNER} = ?2");
            tx.execute(&sql, [&contact, &local.owner_core_id])?;
        }
    }
    Ok(())
}

/// The other side does not take what would have made it: there is none then.
fn declined(tx: &mut Tx, asked: &Asked) -> Result<()> {
    let id = asked.project.as_ref().map(|project| &project.id).or(asked.shared_project_id.as_ref());
    let Some(mut kept) = id.map(|id| tx.find::<Kept>(id.clone())).transpose()?.flatten() else { return Ok(()) };
    if matches!(&*asked.method, "offer" | "decide") && kept.state != State::Revoked {
        kept.state = State::Declined;
        kept.save(tx)?;
        super::watch::changed(tx, &kept, &super::EVERYTHING);
    }
    Ok(())
}

/// Asks the other side about an association. What it takes to ask has to be there still when the answer is.
pub async fn ask<T: DeserializeOwned>(
    app: &'static App,
    asking: &Asking,
    method: &str,
    params: &impl Serialize,
) -> Result<T> {
    ask_as(app, asking, method, params, &RequestId::new().to_string()).await
}

/// The same, under a name that the other side knows it by when it is asked again.
pub async fn ask_as<T: DeserializeOwned>(
    app: &'static App,
    asking: &Asking,
    method: &str,
    params: &impl Serialize,
    request: &str,
) -> Result<T> {
    let Asking { kept, who } = asking;
    let known = app.read(|view| {
        kept.check_same(view)?;
        known(view, kept)
    })?;
    let source = Some(who.clone());
    let asked = Asked { source, request_id: request.into(), ..said(kept, method, serde_json::to_value(params)?) };
    let answer = ask_contact::<operations::Project>(app, &known, &asked).await?;
    app.read(|view| {
        kept.check_same(view)?;
        if let Actor::Agent { thread_id, .. } = who
            && let Some(thread) = thread_id.thread()
        {
            actor(view, true, thread, &get(view, &kept.shared.id)?)?;
        }
        Ok(())
    })?;
    let unread = |_| Error::Refused(format!("{} gave no {method} that this version can read", known.name));
    serde_json::from_value(answer).map_err(unread)
}

/// Does what was asked under a name, unless it was done already: then what came of it.
pub fn once(
    tx: &mut Tx,
    actor: &str,
    request: &str,
    what: &impl Serialize,
    make: impl FnOnce(&mut Tx) -> Result<String>,
) -> Result<String> {
    let request = words::text("requestId", request, 100, true)?;
    let mut what = serde_json::to_value(what)?;
    what.sort_all_objects();
    let hash = Sha256::digest(serde_json::to_vec(&what)?).to_vec();
    let sql = "SELECT hash, answer FROM shared_receipts WHERE actor = ?1 AND request = ?2";
    let done = tx.all(sql, (actor, &request), |row| Ok((row.get::<_, Vec<u8>>(0)?, row.get(1)?)))?;
    match done.into_iter().next() {
        // Nobody knows what was asked of the Boite before this one, but that it was done.
        Some((before, answer)) if before == hash || before.is_empty() => Ok(answer),
        Some(_) => Err(Error::Invalid("requestId: already used with different content".into())),
        None => {
            let answer = make(tx)?;
            tx.execute("INSERT INTO shared_receipts VALUES (?1, ?2, ?3, ?4)", (actor, request, hash, &answer))?;
            Ok(answer)
        }
    }
}

/// Something was done already as it was asked of the Boite before this one, whose hashes are of other words.
pub fn remember(tx: &mut Tx, actor: &str, request: &str, answer: &str) -> Result<()> {
    tx.execute("INSERT OR IGNORE INTO shared_receipts VALUES (?1, ?2, x'', ?3)", (actor, request, answer)).map(drop)
}
