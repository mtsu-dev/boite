//! Whom the other machines of the group are linked to, by name. Nothing of them has to be open to anybody here: an
//! agent of this machine asks for one all the same, and the machine that has it carries that.

use super::{Known, MOST, changed, copies, list, shown};
use crate::{
    App,
    error::{Error, Result},
    group::{self, readers::admission},
    store::{Db, Tx},
    words::{start, text},
};
use api::{
    Time,
    contacts::{Capabilities, Contact, Link},
    none,
};
use serde::{Deserialize, Serialize};

pub const DOCUMENT: &str = "contacts:held";
const PROJECTS: usize = 256;

/// One of them, as its machine tells the others. Neither its key nor its address is in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Held {
    pub core_id: String,
    pub name: String,
    pub link: Link,
    #[serde(default)]
    pub trusted: bool,
    /// The projects that it opened, by name.
    pub offers: Vec<String>,
    /// It has a mochi that answers for it.
    #[serde(default)]
    pub bot: bool,
    #[serde(default)]
    pub capabilities: Capabilities,
    /// One that was removed and came back is another.
    pub added_at: Time,
    /// Why it did not move to the machine of the mochis.
    #[serde(default, skip_serializing_if = "none")]
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    #[serde(flatten)]
    pub held: Held,
    pub via: String,
    admission: String,
}

/// The contacts of this machine, for the others.
pub fn told(app: &App, db: &Db) -> Result<Vec<Held>> {
    let held = |known: &Known| {
        Ok(Held {
            core_id: known.core_id.clone(),
            name: known.name.clone(),
            link: shown(app, db, known)?.link,
            trusted: known.trusted,
            offers: known.offers.iter().take(PROJECTS).map(|offer| start(&offer.name, 200)).collect(),
            bot: known.bot.is_some(),
            capabilities: known.capabilities.clone().unwrap_or_default(),
            added_at: known.added_at,
            reason: None,
        })
    };
    list(db)?.iter().take(MOST).map(held).collect()
}

fn all(db: &Db) -> Result<Vec<Kept>> {
    db.document(DOCUMENT)
}

/// The machine `via` says whom it is linked to.
pub fn hear(tx: &mut Tx, via: &str, held: Vec<Held>) -> Result<()> {
    if held.len() > MOST {
        return Err(Error::Invalid(format!("mirror.held: expected up to {MOST} contacts")));
    }
    for (at, one) in held.iter().enumerate() {
        text(&format!("mirror.held[{at}].coreId"), &one.core_id, 100, true)?;
        text(&format!("mirror.held[{at}].name"), &one.name, 100, true)?;
        if one.offers.len() > PROJECTS {
            return Err(Error::Invalid(format!("mirror.held[{at}].offers: expected up to {PROJECTS} names")));
        }
    }
    let admission = admission(tx, tx.app, via)?;
    let mut after = all(tx)?;
    after.retain(|kept| kept.via != via);
    after.extend(held.into_iter().map(|held| Kept { held, via: via.into(), admission: admission.clone() }));
    keep(tx, &after)
}

fn keep(tx: &mut Tx, after: &[Kept]) -> Result<()> {
    if all(tx)? != after {
        tx.put_document(DOCUMENT, &after)?;
        changed(tx);
    }
    Ok(())
}

pub fn settle(tx: &mut Tx) -> Result<()> {
    let mut after = all(tx)?;
    after.retain(|kept| admission(tx, tx.app, &kept.via).is_ok_and(|now| now == kept.admission));
    keep(tx, &after)
}

/// Whether the other machines have any.
pub fn has_some(db: &Db) -> Result<bool> {
    Ok(!all(db)?.is_empty())
}

/// Those that this machine knows by name alone, each once.
pub fn others(db: &Db, app: &App) -> Result<Vec<Kept>> {
    let (known, machines) = (copies::everybody(db)?, group::others(db, app)?);
    let mut others = vec![];
    for kept in all(db)? {
        let id = &kept.held.core_id;
        let is_known = known.iter().any(|known| known.core_id == *id)
            || others.iter().any(|other: &Kept| other.held.core_id == *id)
            || machines.iter().any(|machine| machine.card.core_id == *id)
            || app.keys.id == *id;
        if !is_known {
            others.push(kept);
        }
    }
    Ok(others)
}

/// What the owner sees of the contacts of the other machines, on the one where the mochis are.
pub fn for_owner(db: &Db, app: &App) -> Result<Vec<Contact>> {
    let home = group::roster(db)?.and_then(|roster| roster.bots_home);
    if home.is_none_or(|home| home.0 != app.keys.id) {
        return Ok(vec![]);
    }
    let mut contacts = vec![];
    for known in copies::everybody(db)? {
        let Some(machine) = known.through.as_ref().map(|through| through.machine.clone()) else { continue };
        let mut contact = known.shown.clone();
        contact.grants.iter_mut().for_each(|grant| grant.machine = Some(machine.clone()));
        contacts.push(Contact { held_by: Some(machine), ..contact });
    }
    contacts.extend(others(db, app)?.into_iter().map(|Kept { held, via, .. }| Contact {
        core_id: held.core_id,
        machine: held.name.clone(),
        name: held.name,
        trusted: held.trusted,
        link: held.link,
        capabilities: Some(held.capabilities),
        held_by: Some(via),
        ..Contact::default()
    }));
    Ok(contacts)
}
