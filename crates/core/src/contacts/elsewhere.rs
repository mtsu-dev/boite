//! Whom the other machines of the group are linked to, by name. Nothing here has to be open to them: an agent of this
//! machine [writes](super::route) to one all the same, and the machine that has it carries that.

use super::{
    Known, MOST, changed,
    copies::{self, Through},
    handing, list, shown, tier,
};
use crate::{
    App,
    error::{Error, Result},
    group::{self, links, readers::admission},
    order,
    store::{Db, Tx},
    words::{start, text},
};
use api::{
    Time,
    contacts::{Capabilities, Contact, Link, Offer},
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
            reason: handing::why(db, app, &known.core_id)?,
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
    // Of two machines that have the same one, it is always the same that carries for the agents here.
    order::by(&mut after, |one, other| one.via.cmp(&other.via));
    keep(tx, &after)
}

fn keep(tx: &mut Tx, after: &[Kept]) -> Result<()> {
    let before = all(tx)?;
    if before == after {
        return Ok(());
    }
    tx.put_document(DOCUMENT, &after)?;
    changed(tx);
    let links = |all: &[Kept]| all.iter().map(|one| (one.held.core_id.clone(), one.held.link)).collect::<Vec<_>>();
    copies::came_back(tx, &links(&before), &links(after))?;
    let is_same = |one: &Kept, other: &Kept| {
        (&one.via, &one.held.core_id, one.held.added_at) == (&other.via, &other.held.core_id, other.held.added_at)
    };
    for old in before.iter().filter(|old| !after.iter().any(|new| is_same(old, new))) {
        copies::ended(tx, &old.held.core_id)?;
    }
    Ok(())
}

pub fn settle(tx: &mut Tx) -> Result<()> {
    let mut after = all(tx)?;
    after.retain(|kept| admission(tx, tx.app, &kept.via).is_ok_and(|now| now == kept.admission));
    keep(tx, &after)
}

/// Those that this machine knows by name alone, beside the ones it is close to. Each is here once.
pub fn others(db: &Db, close: &[Known]) -> Result<Vec<Kept>> {
    let mut others = vec![];
    for kept in all(db)? {
        let id = &kept.held.core_id;
        let is_known = close.iter().any(|known| known.core_id == *id)
            || others.iter().any(|other: &Kept| other.held.core_id == *id)
            || links::machine(db, id).is_ok();
        if !is_known {
            others.push(kept);
        }
    }
    Ok(others)
}

/// One of them, as whoever writes to it needs it.
pub fn known(db: &Db, Kept { held, via, .. }: Kept) -> Result<Known> {
    let offer = |name| Offer { project_id: String::new(), name, shared_project: None };
    let shown = Contact {
        core_id: held.core_id,
        machine: held.name.clone(),
        name: held.name,
        link: held.link,
        offers: held.offers.into_iter().map(offer).collect(),
        capabilities: Some(held.capabilities),
        added_at: held.added_at,
        ..Contact::default()
    };
    let through = Through { machine: via, min_tier: tier::least(db, None)?, since: Some(held.added_at), asks: None };
    Ok(Known {
        shown,
        public_key: String::new(),
        sealed: String::new(),
        sync_pending: 0,
        announced: None,
        through: Some(through),
        joined: vec![],
    })
}

/// The contact that `machine` is linked to since then, whatever else this one knows of it.
pub fn of(db: &Db, machine: &str, id: &str, since: Time) -> Result<Option<Known>> {
    let is_it = |kept: &Kept| (&*kept.via, &*kept.held.core_id, kept.held.added_at) == (machine, id, since);
    all(db)?.into_iter().find(is_it).map(|kept| known(db, kept)).transpose()
}

/// What the owner sees of the contacts of the other machines, on the one where the mochis are.
pub fn for_owner(db: &Db, app: &App) -> Result<Vec<Contact>> {
    let home = group::roster(db)?.and_then(|roster| roster.bots_home);
    if home.is_none_or(|home| home.0 != app.keys.id) {
        return Ok(vec![]);
    }
    let mut contacts = vec![];
    let close = copies::close(db)?;
    for known in &close {
        let Some(machine) = known.through.as_ref().map(|through| through.machine.clone()) else { continue };
        let mut contact = known.shown.clone();
        contact.grants.iter_mut().for_each(|grant| grant.machine = Some(machine.clone()));
        contacts.push(Contact { held_by: Some(machine), ..contact });
    }
    contacts.extend(others(db, &close)?.into_iter().map(|Kept { held, via, .. }| Contact {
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
