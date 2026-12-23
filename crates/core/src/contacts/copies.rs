//! The contacts that another machine of the group is linked to, as this one keeps them: each with the projects of this
//! machine that were opened to it there, and with what it opened in return. That machine [says](super::mirror) so at
//! every change, and with whatever it [asks](super::relay) for one of them. No copy outlives the place of either
//! machine in the group.

pub use super::sync::Heard;

use super::{
    Known, MOST,
    ask::why_off,
    changed, elsewhere, handing, list, mail, mailboxes, mirror, operations,
    operations::{Deliver, Stands},
    reach, relay,
    relay::RELAYED,
};
use crate::{
    App,
    error::{Error, Result, refuse},
    group::{Member, ask::Operation, readers::admission},
    store::{Db, Tx},
    talk::mail as letters,
    words::text,
};
use api::{
    ProjectId, ThreadId, Time,
    contacts::{Capabilities, Contact, Grant, Link, Offer},
    letters::End,
    none,
    projects::{Project, ProjectKind},
};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

pub const DOCUMENT: &str = "contacts:relayed";
/// How many projects one has at most, and how many relations.
const PROJECTS: usize = 256;
const RELATIONS: usize = 64;
const CLOSED: &str = "Project closed to this contact";

/// A contact, as the machine that is linked to it tells one that has something for it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Copied {
    pub core_id: String,
    pub name: String,
    /// What its owner set for all contacts there.
    pub min_tier: u8,
    pub link: Link,
    /// The projects that the contact opened, by name.
    pub offers: Vec<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub capabilities: Option<Capabilities>,
    #[serde(default)]
    pub project_offers: Vec<Offer>,
    /// The projects here that are open to it.
    pub grants: Vec<Opened>,
    #[serde(default)]
    pub relations: Vec<Joined>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Opened {
    pub project_id: String,
    pub read_threads: bool,
}

/// A conversation here that is in touch with one of the contact.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Joined {
    pub id: String,
    pub thread_id: End,
    pub remote: End,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    #[serde(flatten)]
    copied: Copied,
    /// The machine that is linked to it.
    via: String,
    admission: String,
    /// What a finding here [closed](bar) of what is open to it there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    barred: Vec<String>,
}

/// How a contact is reached that this machine is not linked to.
#[derive(Clone, Debug, PartialEq)]
pub struct Through {
    pub machine: String,
    pub min_tier: u8,
    /// Nothing here is open to it, and it is the contact that came in there [then](super::route).
    pub since: Option<Time>,
    /// The conversation here that asks something of it.
    pub asks: Option<ThreadId>,
}

impl Known {
    /// The same, for what a conversation here asks of it.
    pub fn asked_by(mut self, thread: ThreadId) -> Self {
        if let Some(through) = &mut self.through {
            through.asks = Some(thread);
        }
        self
    }
}

impl Copied {
    fn check(&self, field: &str) -> Result<()> {
        let wrong = |what: &str, expected: &str| Err(Error::Invalid(format!("{field}.{what}: expected {expected}")));
        text(&format!("{field}.coreId"), &self.core_id, 100, true)?;
        text(&format!("{field}.name"), &self.name, 100, true)?;
        if !(1..=3).contains(&self.min_tier) {
            return wrong("minTier", "1, 2 or 3");
        }
        if self.grants.len() > PROJECTS {
            return wrong("grants", "up to 256 projects");
        }
        if self.offers.len().max(self.project_offers.len()) > PROJECTS {
            return wrong("offers", "up to 256 names");
        }
        if self.relations.len() > RELATIONS {
            return wrong("relations", "up to 64 relations");
        }
        Ok(())
    }

    fn is_nothing(&self) -> bool {
        self.grants.is_empty() && self.relations.is_empty()
    }
}

impl From<Kept> for Known {
    fn from(Kept { copied, via, barred, .. }: Kept) -> Self {
        let Copied { core_id, name, min_tier, link, offers, capabilities, project_offers, mut grants, relations } =
            copied;
        grants.retain(|grant| !barred.contains(&grant.project_id));
        let grant = |Opened { project_id, read_threads }| Grant {
            project_id,
            read_threads,
            granted_at: Time(0),
            machine: None,
            name: None,
        };
        let named = |name| Offer { project_id: String::new(), name, shared_project: None };
        let offers = if project_offers.is_empty() { offers.into_iter().map(named).collect() } else { project_offers };
        let shown = Contact {
            core_id,
            machine: name.clone(),
            name,
            link,
            offers,
            capabilities,
            grants: grants.into_iter().map(grant).collect(),
            ..Contact::default()
        };
        Self {
            shown,
            public_key: String::new(),
            sealed: String::new(),
            sync_pending: 0,
            announced: None,
            through: Some(Through { machine: via, min_tier, since: None, asks: None }),
            joined: relations,
        }
    }
}

fn all(db: &Db) -> Result<Vec<Kept>> {
    db.document(DOCUMENT)
}

/// Those that something here is open to, and those that this machine is linked to. Each is here once, with all that is
/// open to it here, whoever opened it.
pub fn close(db: &Db) -> Result<Vec<Known>> {
    let mut close = list(db)?;
    for copy in all(db)?.into_iter().map(Known::from) {
        match close.iter_mut().find(|known| known.core_id == copy.core_id) {
            Some(known) => {
                known.shown.grants.extend(copy.shown.grants);
                known.joined.extend(copy.joined);
            }
            None => close.push(copy),
        }
    }
    Ok(close)
}

/// Everybody that a conversation of this machine can write to: any contact of any machine of the group.
pub fn everybody(db: &Db) -> Result<Vec<Known>> {
    let mut everybody = close(db)?;
    for other in elsewhere::others(db, &everybody)? {
        everybody.push(elsewhere::known(db, other)?);
    }
    Ok(everybody)
}

pub fn met(db: &Db, id: &str) -> Result<Option<Known>> {
    Ok(everybody(db)?.into_iter().find(|known| known.core_id == id))
}

/// Whoever asks, as it stands now. What is said to come from one stands as it was said.
pub fn again(db: &Db, from: &Known) -> Result<Known> {
    if from.through.is_some() {
        return Ok(from.clone());
    }
    met(db, &from.core_id)?.ok_or_else(|| Error::Invalid(super::UNKNOWN.into()))
}

/// The machine of the group that is linked to it.
pub fn holder(db: &Db, id: &str) -> Result<Option<String>> {
    Ok(all(db)?.into_iter().find(|kept| kept.copied.core_id == id).map(|kept| kept.via))
}

/// Those that `machine` is linked to, and this one is not.
pub fn through(db: &Db, machine: &str) -> Result<Vec<Known>> {
    let is_through = |known: &Known| known.through.as_ref().is_some_and(|through| through.machine == machine);
    Ok(everybody(db)?.into_iter().filter(is_through).collect())
}

/// Takes what `via` says of its contacts: of every one of them, or of the one it asks something for.
pub fn take(tx: &mut Tx, via: &str, copies: Vec<Copied>, is_whole: bool) -> Result<()> {
    let admission = admission(tx, tx.app, via)?;
    let before = all(tx)?;
    let mut after = before.clone();
    let is_of = |kept: &Kept, copied: &Copied| kept.via == via && kept.copied.core_id == copied.core_id;
    after.retain(|kept| {
        let said = copies.iter().find(|copied| is_of(kept, copied));
        kept.via != via || said.map_or(!is_whole, |copied| !copied.is_nothing())
    });
    for copied in copies.into_iter().filter(|copied| !copied.is_nothing()) {
        let place = after.iter().position(|kept| is_of(kept, &copied));
        let mut barred = place.map(|place| after[place].barred.clone()).unwrap_or_default();
        barred.retain(|project| !is_whole || copied.grants.iter().any(|grant| grant.project_id == *project));
        let kept = Kept { copied, via: via.into(), admission: admission.clone(), barred };
        match place {
            Some(place) => after[place] = kept,
            None => after.push(kept),
        }
    }
    put(tx, &before, &after)
}

fn put(tx: &mut Tx, before: &[Kept], after: &[Kept]) -> Result<()> {
    if before == after {
        return Ok(());
    }
    tx.put_document(DOCUMENT, &after)?;
    changed(tx);
    let links = |all: &[Kept]| all.iter().map(|one| (one.copied.core_id.clone(), one.copied.link)).collect::<Vec<_>>();
    came_back(tx, &links(before), &links(after))?;
    for old in before {
        let is_same = |new: &&Kept| new.via == old.via && new.copied.core_id == old.copied.core_id;
        narrowed(tx, &old.copied, after.iter().find(is_same).map(|new| &new.copied))?;
    }
    Ok(())
}

/// Closes a project of this machine to a contact, whoever opened it. The machine that is linked to it still says that it
/// is open, which counts again once its owner closed it there and opened it anew.
pub fn bar(tx: &mut Tx, contact: &str, project: &str) -> Result<()> {
    let before = all(tx)?;
    let mut after = before.clone();
    for kept in after.iter_mut().filter(|kept| kept.copied.core_id == contact) {
        let is_open = kept.copied.grants.iter().any(|grant| grant.project_id == project);
        if is_open && !kept.barred.iter().any(|barred| barred == project) {
            kept.barred.push(project.into());
        }
    }
    put(tx, &before, &after)
}

/// What waits for one that is there again goes now.
pub fn came_back(tx: &mut Tx, before: &[(String, Link)], after: &[(String, Link)]) -> Result<()> {
    for now in after.iter().filter(|now| now.1 == Link::Connected && !before.contains(now)) {
        if !letters::waiting(tx, &now.0)?.is_empty() {
            super::call(tx, &now.0)?;
        }
    }
    Ok(())
}

/// What is not open any more to a contact ends for its letters too.
fn narrowed(tx: &mut Tx, old: &Copied, now: Option<&Copied>) -> Result<()> {
    let id = &old.core_id;
    if let Some(now) = now {
        let is_left = |project: &str| now.grants.iter().any(|grant| grant.project_id == project);
        let is_gone = |project: &str| old.grants.iter().any(|grant| grant.project_id == project) && !is_left(project);
        reach::leave(tx, id, is_gone)?;
    } else {
        return ended(tx, id);
    }
    reach::shut(tx, id, CLOSED)
}

/// Another machine is linked to a contact no longer, or has nothing here for it.
pub fn ended(tx: &mut Tx, id: &str) -> Result<()> {
    if met(tx, id)?.is_none() {
        reach::forget(tx, id, |_, _| Ok(true))?;
        mail::forget(tx, id)?;
    }
    reach::shut(tx, id, CLOSED)
}

/// Somebody may have left the group, or come back to it: what they said before is worth nothing.
pub fn settle(tx: &mut Tx) -> Result<()> {
    let before = all(tx)?;
    let mut after = before.clone();
    after.retain(|kept| admission(tx, tx.app, &kept.via).is_ok_and(|now| now == kept.admission));
    put(tx, &before, &after)?;
    elsewhere::settle(tx)?;
    // Another machine may speak for the group now.
    tx.then(handing::settle);
    mailboxes::settle(tx)
}

// What the machine that is linked to a contact asks of this one.

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Of {
    pub project_id: String,
}

#[derive(Serialize, Deserialize)]
pub struct Named {
    pub name: String,
}

/// Whether a project can be opened to somebody, and what it is called.
pub async fn project(app: &'static App, _: Member, Of { project_id }: Of) -> Result<Named> {
    let id = project_id.parse::<ProjectId>().ok();
    let project = app.read(|view| id.map_or(Ok(None), |id| view.find::<Project>(id)))?;
    let is_open = |project: &Project| project.archived != Some(true) && project.kind != Some(ProjectKind::Drafts);
    match project.filter(is_open) {
        Some(project) => Ok(Named { name: crate::words::start(&project.name, 200) }),
        None => refuse!("no unarchived project {project_id}"),
    }
}

/// All that it tells this machine of its contacts.
pub async fn hear(app: &'static App, from: Member, told: mirror::Told) -> Result<Heard> {
    let mirror::Told { contacts, held } = told;
    if contacts.len() > MOST {
        return Err(Error::Invalid(format!("mirror.contacts: expected up to {MOST} contacts")));
    }
    for (at, copied) in contacts.iter().enumerate() {
        copied.check(&format!("mirror.contacts[{at}]"))?;
    }
    app.write(|tx| {
        elsewhere::hear(tx, &from.card.core_id, held.unwrap_or_default())?;
        take(tx, &from.card.core_id, contacts, true)
    })?;
    Ok(Heard { ok: true })
}

/// What a contact asks for, through the machine that is linked to it.
pub async fn asked(app: &'static App, from: Member, asked: relay::In) -> Result<Box<RawValue>> {
    let relay::In { contact, operation, payload } = asked;
    contact.check("relay.contact")?;
    let is_letter = [Deliver::NAME, Stands::NAME].contains(&&*operation);
    let is_open = !contact.grants.is_empty() || is_letter && !contact.relations.is_empty();
    let via = from.card.core_id;
    // As a contact that is linked elsewhere, even when this machine has a link of its own to it. One that a finding here
    // closed everything to finds nothing.
    let known = app.write(|tx| {
        take(tx, &via, vec![contact.clone()], false)?;
        let is_it = |kept: &Kept| kept.via == via && kept.copied.core_id == contact.core_id;
        Ok(all(tx)?.into_iter().find(is_it).map(Known::from))
    })?;
    if let Some(why) = why_off(app) {
        refuse!("{why}");
    }
    let Some(known) = known.filter(|_| is_open) else {
        refuse!("nothing of this machine is opened to that contact any more");
    };
    if !RELAYED.contains(&&*operation) {
        refuse!("{operation}: a contact asks for that where it is linked");
    }
    operations::run(app, known, &operation, payload.get()).await
}

/// Whether a relation that another machine keeps joins these two.
pub fn joins(known: &Known, thread: ThreadId, from: &End) -> bool {
    known.joined.iter().any(|one| one.thread_id == thread && one.remote == *from)
}
