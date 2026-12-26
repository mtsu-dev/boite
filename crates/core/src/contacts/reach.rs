//! What a contact reaches of this machine: the conversations of the projects that were opened to it, those in
//! [touch](super::relations) with one of its own, and for a week those that wrote to it. Whatever it asks for that is
//! none of these gets the same answer as what does not exist.

use super::{Known, barred, call, change, copies, follow::Way, get, list, operator, relay, shown};
use crate::{
    error::{Error, Result},
    group, letters,
    router::Ctx,
    store::{Db, Tx},
    words::start,
};
use api::{
    ProjectId, ThreadId, Time,
    contacts::{Contact, Grant, GrantParams, Offer, RevokeParams, SharedProject},
    letters::{End, HERE, Origin},
    projects::Project,
    threads::Thread,
};
use std::{collections::BTreeMap, time::Duration};

/// When each conversation wrote to each contact last, by both.
pub const RECENT: &str = "contacts:recent";
/// How long it hears back.
pub const HEARS: Duration = Duration::from_secs(7 * 24 * 60 * 60);

pub type Recent = BTreeMap<String, BTreeMap<String, Time>>;

/// Opens a project of this machine, or says anew whether what was said in it is read.
pub async fn open(Ctx { app, .. }: Ctx, asked: GrantParams) -> Result<Contact> {
    let GrantParams { core_id, project_id, read_threads, machine } = asked;
    let far = machine.filter(|machine| !machine.is_empty() && *machine != app.keys.id);
    let Some(machine) = far else {
        return app.write(|tx| {
            barred::lift(tx, &core_id, &project_id)?;
            grant(tx, &core_id, &project_id, read_threads)?;
            shown(app, tx, &get(tx, &core_id)?)
        });
    };
    let member = app.read(|view| {
        super::check(view)?;
        get(view, &core_id)?;
        group::member(view, &machine).map_err(|_| Error::Invalid(NO_MACHINE.into()))
    })?;
    let name = relay::project(app, &member, &project_id).await?;
    app.write(|tx| {
        super::check(tx)?;
        group::member(tx, &machine).map_err(|_| Error::Invalid(NO_MACHINE.into()))?;
        let known = put(tx, &core_id, &project_id, read_threads, Some((machine, name)))?;
        shown(app, tx, &known)
    })
}

const NO_MACHINE: &str = "machine: expected the core id of a machine of this core's group";

/// The same, and gives the project.
pub fn grant(tx: &mut Tx, contact: &str, project: &str, read_threads: Option<bool>) -> Result<Project> {
    super::check(tx)?;
    let found = project.parse::<ProjectId>().ok().map(|id| tx.find::<Project>(id)).transpose()?.flatten();
    let Some(found) = found.filter(|project| project.archived != Some(true)) else {
        return Err(Error::Invalid("projectId: expected an unarchived project of this core".into()));
    };
    put(tx, contact, project, read_threads, None)?;
    Ok(found)
}

/// Writes that a project is open, of this machine or of the one that is named with what it calls it.
fn put(
    tx: &mut Tx,
    contact: &str,
    project: &str,
    read_threads: Option<bool>,
    there: Option<(String, String)>,
) -> Result<Known> {
    let (now, (machine, name)) = (tx.now, there.unzip());
    let known = change(tx, contact, |known| {
        match known.grants.iter_mut().find(|grant| grant.project_id == project && grant.machine == machine) {
            Some(grant) => {
                grant.read_threads = read_threads.unwrap_or(grant.read_threads);
                grant.name = name;
            }
            None => known.grants.push(Grant {
                project_id: project.into(),
                read_threads: read_threads.unwrap_or(false),
                granted_at: now,
                machine,
                name,
            }),
        }
        known.sync_pending += 1;
        Ok(())
    })?;
    call(tx, contact)?;
    Ok(known)
}

/// Closes one. Its conversations hear from the contact no longer, until they write to it again.
pub fn close(tx: &mut Tx, asked: RevokeParams) -> Result<Contact> {
    let RevokeParams { core_id, project_id, machine } = asked;
    let machine = machine.filter(|machine| !machine.is_empty() && *machine != tx.app.keys.id);
    change(tx, &core_id, |known| {
        known.grants.retain(|grant| grant.project_id != project_id || grant.machine != machine);
        known.sync_pending += 1;
        Ok(())
    })?;
    if machine.is_none() {
        leave(tx, &core_id, |project| project == project_id)?;
        shut(tx, &core_id, "Project closed to this contact")?;
    }
    call(tx, &core_id)?;
    shown(tx.app, tx, &get(tx, &core_id)?)
}

/// The conversations of some projects hear from a contact no longer.
pub fn leave(tx: &mut Tx, contact: &str, is_closed: impl Fn(&str) -> bool) -> Result<()> {
    forget(tx, contact, |tx, thread| {
        let thread = thread.parse().ok().map(|id: ThreadId| tx.find::<Thread>(id)).transpose()?.flatten();
        Ok(thread.and_then(|thread| thread.project_id).is_some_and(|project| is_closed(&project.to_string())))
    })
}

/// A project is gone, for every contact.
pub fn closed(tx: &mut Tx, project: ProjectId) -> Result<()> {
    let project = project.to_string();
    for known in list(tx)? {
        if known.grants.iter().any(|grant| grant.machine.is_none() && grant.project_id == project) {
            close(tx, RevokeParams { core_id: known.shown.core_id, project_id: project.clone(), machine: None })?;
        }
    }
    Ok(())
}

/// What a contact is told that is open to it, by name.
pub fn offers(db: &Db, own: &str, known: &Known) -> Result<Vec<Offer>> {
    let mut offers = vec![];
    for grant in &known.grants {
        let shared = |machine: &str| SharedProject {
            owner_core_id: own.into(),
            core_id: machine.into(),
            project_id: grant.project_id.clone(),
        };
        if let Some(machine) = &grant.machine {
            let name = grant.name.as_ref().map_or_else(|| "project".into(), |name| start(name, 200));
            offers.push(Offer { project_id: grant.project_id.clone(), name, shared_project: Some(shared(machine)) });
            continue;
        }
        let project = grant.project_id.parse().ok().map(|id: ProjectId| db.find::<Project>(id)).transpose()?.flatten();
        let Some(project) = project.filter(|project| project.archived != Some(true)) else { continue };
        let name = start(&project.name, 200);
        offers.push(Offer { project_id: grant.project_id.clone(), name, shared_project: Some(shared(own)) });
    }
    Ok(offers)
}

fn granted<'a>(known: &'a Known, thread: &Thread) -> Option<&'a Grant> {
    let project = thread.project_id?.to_string();
    known.grants.iter().find(|grant| grant.machine.is_none() && grant.project_id == project)
}

/// What a project that is open is called, whatever machine of the group has it.
pub fn granted_name(db: &Db, grant: &Grant) -> Result<String> {
    if let Some(name) = &grant.name {
        return Ok(name.clone());
    }
    let project = grant.project_id.parse().ok().map(|id: ProjectId| db.find::<Project>(id)).transpose()?.flatten();
    Ok(project.map_or_else(|| grant.project_id.clone(), |project| project.name))
}

/// Whether its agents see that a conversation is there.
pub fn is_open(known: &Known, thread: &Thread) -> bool {
    granted(known, thread).is_some()
}

/// Whether they read what was said in it.
pub fn may_read(known: &Known, thread: &Thread) -> bool {
    granted(known, thread).is_some_and(|grant| grant.read_threads)
}

/// Whether a letter `from` one of its conversations may come to one here.
pub fn may_reach(db: &Db, known: &Known, thread: &Thread, from: &End) -> Result<bool> {
    if thread.archived {
        return Ok(false);
    }
    if is_open(known, thread)
        || copies::joins(known, thread.id, from)
        || operator::joins(db, &known.core_id, &thread.id.into(), from)?
    {
        return Ok(true);
    }
    // It may have written before that, or since.
    if let Some(project) = thread.project_id
        && barred::is_barred(db, &known.core_id, &project.to_string())?
    {
        return Ok(false);
    }
    let recent: Recent = db.document(RECENT)?;
    let wrote = recent.get(&thread.id.to_string()).and_then(|contacts| contacts.get(&known.core_id));
    Ok(wrote.is_some_and(|wrote| Time::now() < *wrote + HEARS))
}

/// A conversation writes to a contact, and hears back from it.
pub fn wrote(tx: &mut Tx, thread: ThreadId, contact: &str) -> Result<()> {
    let (now, known) = (tx.now, copies::everybody(tx)?);
    let mut recent: Recent = tx.document(RECENT)?;
    recent.entry(thread.to_string()).or_default().insert(contact.into(), now);
    for contacts in recent.values_mut() {
        contacts.retain(|id, wrote| now < *wrote + HEARS && known.iter().any(|known| known.core_id == *id));
    }
    recent.retain(|_, contacts| !contacts.is_empty());
    tx.put_document(RECENT, &recent)
}

/// The contact is reached at another machine, and is heard for as long as it was to be.
pub fn follow(tx: &mut Tx, way: &Way) -> Result<()> {
    let mut recent: Recent = tx.document(RECENT)?;
    for contacts in recent.values_mut() {
        if let Some(wrote) = contacts.remove(way.from) {
            let latest = contacts.entry(way.to.into()).or_insert(wrote);
            *latest = wrote.max(*latest);
        }
    }
    tx.put_document(RECENT, &recent)
}

/// Those that `is_one` says hear back no longer.
pub fn forget(tx: &mut Tx, contact: &str, is_one: impl Fn(&Tx, &str) -> Result<bool>) -> Result<()> {
    let mut recent: Recent = tx.document(RECENT)?;
    for (thread, contacts) in &mut recent {
        if contacts.contains_key(contact) && is_one(tx, thread)? {
            contacts.remove(contact);
        }
    }
    recent.retain(|_, contacts| !contacts.is_empty());
    tx.put_document(RECENT, &recent)
}

/// What it wrote that waits here for a conversation it no longer reaches goes back.
pub fn shut(tx: &mut Tx, contact: &str, why: &str) -> Result<()> {
    let known = copies::met(tx, contact)?;
    let waiting = "WHERE status IN ('queued', 'received', 'uncertain') AND status = 'received'
        AND data ->> '$.from.coreId' = ?1 AND data ->> '$.to.coreId' = ?2";
    for letter in letters::all(tx, waiting, (contact, HERE))? {
        // What this core says of a request is no letter of theirs.
        if letter.origin == Origin::Contact && known.is_some() {
            continue;
        }
        let to = letter.to.thread_id.thread().map(|id| tx.find::<Thread>(id)).transpose()?.flatten();
        let reaches = match (&known, &to) {
            (Some(known), Some(to)) => may_reach(tx, known, to, &letter.from.thread_id)?,
            _ => false,
        };
        if !reaches {
            letters::reject(tx, &letter, why)?;
        }
    }
    Ok(())
}
