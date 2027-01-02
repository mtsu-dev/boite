//! A merge taken back: those that it put away are there again, with what was theirs. What came since goes to the one
//! whose face the merged one had.

use super::{Kept, Record, blocked, gather};
use crate::{
    error::{Error, Result, refuse},
    mochis::{Mochi, afar, desk, mail, profile, remote, triggers, wakes},
    requests::Request,
    store::{Db, Document, Tx},
};
use api::{
    MochiId, ThreadId,
    merges::{Old, Origins, UndoBlock, UndoParams, Undone},
    mochis::{Draft, Standing},
    triggers::Source,
};
use serde_json::json;
use std::collections::HashMap;

/// What a mochi was made of, and whether that can be undone now.
pub fn origins(db: &Db, mochi: &Mochi) -> Result<Option<Origins>> {
    let id = mochi.profile.id;
    let Some(record) = Kept::of(db, id)?.0.filter(|record| !record.undone) else { return Ok(None) };
    let undo = held(db, id, &record)?;
    let from = record.from.into_iter().map(|old| Old { agent_id: old.id, name: old.name }).collect();
    Ok(Some(Origins { at: record.at, from, undo }))
}

/// The names of those that one was made of, while that can be undone.
pub fn names(db: &Db, id: MochiId) -> Result<Vec<String>> {
    let record = Kept::of(db, id)?.0.filter(|record| !record.undone);
    Ok(record.into_iter().flat_map(|record| record.from).map(|old| old.name).collect())
}

/// Why a merge cannot be undone now.
fn held(db: &Db, id: MochiId, record: &Record) -> Result<Option<UndoBlock>> {
    let Some(merged) = db.find::<Mochi>(id)? else { return Ok(Some(UndoBlock::Gone)) };
    let olds = record.from.iter().map(|old| db.find::<Mochi>(old.id)).collect::<Result<Option<Vec<_>>>>()?;
    let Some(olds) = olds else { return Ok(Some(UndoBlock::Gone)) };
    for other in Kept::ids(db)? {
        let other = Kept::of(db, other)?.0.filter(|other| !other.undone);
        if other.is_some_and(|other| other.from.iter().any(|old| old.id == id)) {
            return Ok(Some(UndoBlock::MergedAgain));
        }
    }
    if olds.iter().any(|old| old.profile.own.status != Standing::Archived) {
        return Ok(Some(UndoBlock::Restored));
    }
    let is_away = merged.profile.own.status == Standing::Archived;
    Ok((!is_away && blocked(db, &merged)?.is_some()).then_some(UndoBlock::Busy))
}

pub fn undo(tx: &mut Tx, UndoParams { agent_id: id, request_id }: UndoParams) -> Result<Undone> {
    let request = request_id.map(|request| Request::new("merge-undo", &request, &json!(id))).transpose()?;
    let is_made = request.as_ref().map(|request| request.before(tx)).transpose()?.flatten().is_some();
    let Some(record) = Kept::of(tx, id)?.0.filter(|record| is_made || !record.undone) else {
        refuse!("agentId: {id} is no merged mochi, or its merge was undone already")
    };
    let agent_ids: Vec<_> = record.from.iter().map(|old| old.id).collect();
    if is_made {
        return Ok(Undone { agent_ids });
    }
    if let Some(block) = held(tx, id, &record)? {
        let why = match block {
            UndoBlock::Gone => "one of the mochis it was made of, or the merged one, was deleted",
            UndoBlock::Restored => "one of the mochis it was made of was restored meanwhile",
            UndoBlock::MergedAgain => "it was merged again into another mochi; undo that merge first",
            UndoBlock::Busy => "it is at work or waits on the user; wait until it is free",
        };
        let about = json!({ "field": "agentId", "reason": block });
        return Err(Error::Because(format!("agents.merge.undo: {why}"), about));
    }
    let mut owners = remotes_back(tx, id, &record)?;
    triggers_back(tx, id, &record, &mut owners)?;
    desk_back(tx, id, &record)?;
    afar::give_back(tx, id, record.into, &record.from.iter().map(|old| old.id).collect::<Vec<_>>())?;
    owners.extend(record.entrusted.iter().map(|(thread, old)| (thread.to_string(), *old)));
    facts_back(tx, id, &record, &owners)?;
    stand(tx, id, Standing::Archived)?;
    let ids: Vec<_> = record.from.iter().map(|old| old.id).collect();
    for old in record.from.iter().filter(|old| old.standing != Standing::Archived) {
        profile::refuse_taken(tx, tx.get::<Mochi>(old.id)?.name(), &ids)?;
    }
    for old in &record.from {
        stand(tx, old.id, old.standing)?;
        wakes::consider(tx, old.id)?;
    }
    if let Some(request) = request {
        request.remember(tx, id)?;
    }
    Kept(Some(Record { undone: true, ..record })).put(tx, id)?;
    Ok(Undone { agent_ids })
}

fn stand(tx: &mut Tx, id: MochiId, status: Standing) -> Result<()> {
    let mochi = tx.get::<Mochi>(id)?;
    let (own, config) = (Draft { status, ..mochi.profile.own.clone() }, mochi.config.clone());
    profile::rewrite(tx, mochi, own, config).map(drop)
}

/// The outside agents reach those they did before, by the same name. Gives who has each now.
fn remotes_back(tx: &mut Tx, id: MochiId, record: &Record) -> Result<HashMap<String, MochiId>> {
    let mut owners = HashMap::new();
    for access in remote::of(tx, id)? {
        let before = record.remotes.iter().find(|(known, ..)| *known == access.id);
        let (owner, name) = before.map_or((record.into, access.name.clone()), |(_, old, name)| (*old, name.clone()));
        owners.insert(access.id.to_string(), owner);
        gather::give(tx, access, owner, name)?;
    }
    Ok(owners)
}

/// Each has its triggers again, on as they were, and its mail. One for mail goes where that mail is read.
fn triggers_back(tx: &mut Tx, id: MochiId, record: &Record, owners: &mut HashMap<String, MochiId>) -> Result<()> {
    for mailbox in mail::of(tx, id)? {
        let before = record.mailboxes.iter().find(|(known, _)| *known == mailbox.id);
        let owner = before.map_or(record.into, |(_, old)| *old);
        owners.insert(mailbox.id.to_string(), owner);
        mail::give(tx, mailbox, owner)?;
    }
    for trigger in triggers::of(tx, id)? {
        let before = record.triggers.iter().find(|(known, ..)| *known == trigger.id);
        let reads = match &trigger.own.source {
            Source::Mail { mailbox_id, .. } => owners.get(&mailbox_id.to_string()).copied(),
            _ => None,
        };
        let (owner, enabled) = before.map_or((record.into, trigger.own.enabled), |(_, old, was_on)| (*old, *was_on));
        let owner = reads.unwrap_or(owner);
        owners.insert(trigger.id.to_string(), owner);
        triggers::give(tx, trigger, owner, enabled)?;
    }
    Ok(())
}

fn desk_back(tx: &mut Tx, id: MochiId, record: &Record) -> Result<()> {
    let was_given = |thread: ThreadId| record.entrusted.iter().any(|(known, _)| *known == thread);
    for (thread, old) in &record.entrusted {
        // One that is over left the merged one, and leaves the one that had it.
        let given =
            desk::places(tx, id)?.into_iter().find(|place| place.thread == *thread && place.objective.is_some());
        match given.zip(desk::places(tx, *old)?.into_iter().find(|place| place.thread == *thread)) {
            Some((now, mut place)) => {
                place.objective = now.objective;
                desk::put(tx, *old, &place)?;
            }
            None => desk::release(tx, *old, *thread)?,
        }
    }
    let ids: Vec<_> = record.from.iter().map(|old| old.id).collect();
    let held = gather::places(tx, &ids)?;
    for place in desk::places(tx, id)? {
        let is_gained = match held.iter().find(|held| held.thread == place.thread) {
            Some(held) => place.origin > held.origin || place.objective.is_some(),
            None => !record.desk.contains(&place.thread) || was_given(place.thread),
        };
        if is_gained {
            let own = desk::places(tx, record.into)?.into_iter().find(|own| own.thread == place.thread);
            let place = own.map_or(place.clone(), |own| place.clone().with(&own));
            desk::put(tx, record.into, &place)?;
        }
    }
    Ok(())
}

/// What the merged one had yet to hear: each old one hears of the conversations on its desk, and else the one that has
/// what it is about.
fn facts_back(tx: &mut Tx, id: MochiId, record: &Record, owners: &HashMap<String, MochiId>) -> Result<()> {
    tx.execute("DELETE FROM facts WHERE mochi = ?1 AND (key = 'asked:merged' OR key GLOB 'routine:*')", [id])?;
    let sql = "SELECT key, thread FROM facts WHERE mochi = ?1 AND turn IS NULL";
    for (key, thread) in tx.all(sql, [id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<ThreadId>>(1)?)))? {
        let mut hearers = vec![];
        for old in record.from.iter().filter(|_| thread.is_some()) {
            let is_here = desk::places(tx, old.id)?.iter().any(|place| Some(place.thread) == thread);
            if is_here || thread.map_or(Ok(false), |thread| afar::hears(tx, old.id, thread))? {
                hearers.push(old.id);
            }
        }
        if hearers.is_empty() {
            hearers.push(key.split(':').find_map(|part| owners.get(part)).copied().unwrap_or(record.into));
        }
        for old in hearers {
            let copy = "INSERT OR REPLACE INTO facts (mochi, key, text, thread, wakes, needs, at)
                SELECT ?3, key, text, thread, wakes, needs, at FROM facts WHERE mochi = ?1 AND key = ?2";
            tx.execute(copy, (id, &key, old))?;
        }
    }
    tx.execute("DELETE FROM facts WHERE mochi = ?1 AND turn IS NULL", [id]).map(drop)
}
