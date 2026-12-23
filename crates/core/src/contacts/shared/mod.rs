//! Two projects of two people that [belong together](api::shared): each owner said so, for one of its own that is
//! [open](super::reach) to the contact. Each side keeps a record of it, decides alone on what the other may do here,
//! and [tells](queue) it. What the other side then [asks](hear) says who asks and what it knows of that decision: one
//! that changed meanwhile is asked again.

mod agents;
mod closed;
mod deeds;
mod former;
mod hear;
mod lent;
mod look;
mod owner;
mod queue;
mod review;
mod watch;
mod work;

pub use agents::{
    ELSEWHERE, address, admit, belongs, directory, has_one, is_over, parted, read, refuse_plain, search, sender,
};
pub use closed::{Side, bound, caught, check_files, may_call, refuse_pieces, strayed};
pub use former::{Former, take_over};
pub use hear::hear;
pub use owner::{forget, settle};
pub use work::{Former as FormerWork, base, check_offer, drop_job, end_job, ended, job, job_of, refuse_turn, take_job};

use super::{Known, call, find, held, tier};
use crate::{
    App,
    error::{Error, Result, refuse},
    protected,
    router::Routes,
    shared::Turnstile,
    store::{Db, Row, Tx, View},
    talk,
};
use api::{
    ProjectId, ThreadId,
    contacts::{Grant, Link},
    letters::Mode,
    projects::Project,
    shared::{
        Access, Actor, Configure, Connection, Decide, Get, GetReviewer, Kind, List, Named, Offer, OverridesParams,
        Place, Protection, Read, ReviewConfig, Revoke, Scope, Search, Shared, State, Subscribe, ThreadRef, Threads,
        View as Seen,
    },
    threads::{Thread, ThreadParams},
};
use serde::{Deserialize, Serialize};
use std::ops::{Deref, DerefMut};

const UNKNOWN: &str = "sharedProjectId: expected an associated project of this core";
const NOT_ACTIVE: &str = "sharedProjectId: association or project grant is not active";
const CHANGED: &str = "sharedProjectId: grant changed during request";
const NO_SOURCE: &str =
    "threadId: expected an unarchived source of the associated project with remote coordination enabled";
const EVERYTHING: [Kind; 3] = [Kind::Threads, Kind::Compute, Kind::Access];

/// What is known of them only while the core runs.
#[derive(Default)]
pub struct Live {
    /// One at a time tells a contact.
    telling: Turnstile<String>,
    /// One at a time asks for a job to be taken.
    asking: Turnstile<String>,
    watch: watch::Watched,
    review: review::Live,
}

/// An association, with what only this side knows of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Kept {
    #[serde(flatten)]
    shared: Shared,
    /// Which of its two projects is the one here.
    own: usize,
    contact: String,
    project: String,
    /// What was open to the contact when this side last looked. Another grant is another consent.
    opened: Option<Grant>,
    /// The conversation whose profiles the other side may take.
    #[serde(default)]
    host: Option<ThreadId>,
    /// Who looks at what the other side does here.
    #[serde(default)]
    review: ReviewConfig,
}

impl Deref for Kept {
    type Target = Shared;

    fn deref(&self) -> &Shared {
        &self.shared
    }
}

impl DerefMut for Kept {
    fn deref_mut(&mut self) -> &mut Shared {
        &mut self.shared
    }
}

impl Row for Kept {
    const TABLE: &'static str = "shared_projects";
    const NAME: &'static str = "association";
    type Id = String;

    fn id(&self) -> String {
        self.shared.id.clone()
    }
}

impl Kept {
    /// One that the owner here proposes (`own` is 0), or that came in.
    fn new(db: &Db, shared: Shared, own: usize) -> Result<Self> {
        let (contact, project) =
            (shared.projects[1 - own].owner_core_id.clone(), shared.projects[own].project_id.clone());
        let opened = grant(db, &contact, &project)?;
        Ok(Self { shared, own, contact, project, opened, host: None, review: ReviewConfig::default() })
    }

    fn local(&self) -> &Place {
        &self.projects[self.own]
    }

    fn remote(&self) -> &Place {
        &self.projects[1 - self.own]
    }

    /// What the other side may do here.
    fn given(&self) -> &Access {
        &self.access[self.own]
    }

    /// What this one may do there.
    fn had(&self) -> &Access {
        &self.access[1 - self.own]
    }

    fn save(&mut self, tx: &mut Tx) -> Result<()> {
        self.shared.updated_at = tx.now;
        super::changed(tx);
        tx.put(self)?;
        review::changed(tx);
        protected::check_lent(tx);
        work::settle(tx, Some(&self.shared.id))
    }

    /// Whether both owners still agree to it.
    fn is_active(&self, db: &Db) -> Result<bool> {
        let is_agreed = self.state == State::Active && self.access.iter().all(|access| access.revoked_at.is_none());
        Ok(is_agreed && grant(db, &self.contact, &self.project)?.is_some())
    }

    fn check_active(&self, db: &Db) -> Result<()> {
        if self.is_active(db)? { Ok(()) } else { refuse!("{NOT_ACTIVE}") }
    }

    /// It is active, and neither side changed what the other may do since.
    fn check_same(&self, db: &Db) -> Result<()> {
        let now = get(db, &self.shared.id)?;
        now.check_active(db)?;
        let is_same = (0..2).all(|side| now.access[side].revision == self.access[side].revision);
        if is_same { Ok(()) } else { refuse!("{CHANGED}") }
    }
}

/// What the contact was given of a project that is still there.
fn grant(db: &Db, contact: &str, project: &str) -> Result<Option<Grant>> {
    let is_there = match project.parse::<ProjectId>() {
        Ok(id) => db.find::<Project>(id)?.is_some_and(|project| project.archived != Some(true)),
        Err(_) => false,
    };
    let known = find(db, contact)?.filter(|_| is_there);
    let is_it = |grant: &Grant| grant.machine.is_none() && grant.project_id == project;
    Ok(known.and_then(|known| known.shown.grants.into_iter().find(is_it)))
}

fn get(db: &Db, id: &str) -> Result<Kept> {
    match db.find::<Kept>(id.to_owned())? {
        Some(kept) => Ok(kept),
        None => refuse!("{UNKNOWN}"),
    }
}

/// Those with a contact, the oldest first.
fn of_contact(db: &Db, contact: &str) -> Result<Vec<Kept>> {
    db.rows("WHERE contact = ?1 ORDER BY rowid", [contact])
}

fn list_all(db: &Db) -> Result<Vec<Kept>> {
    db.rows("ORDER BY rowid", [])
}

fn of_project(db: &Db, project: ProjectId) -> Result<Vec<Kept>> {
    db.rows("WHERE project = ?1 ORDER BY rowid", [project.to_string()])
}

/// A question about an association, of somebody here or of the other side.
#[derive(Clone)]
struct Asking {
    kept: Kept,
    who: Actor,
}

impl Asking {
    /// The owner here asks.
    fn owner(kept: Kept) -> Self {
        let who = Actor::Human { project: kept.local().clone() };
        Self { kept, who }
    }

    /// Whoever looks at a conversation here asks, or its agent.
    fn open(db: &Db, app: &App, is_agent: bool, scope: &Scope) -> Result<Self> {
        let kept = get(db, &scope.shared_project_id)?;
        kept.check_active(db)?;
        let who = actor(db, app, is_agent, scope.thread_id, &kept)?;
        Ok(Self { kept, who })
    }
}

/// Who asks from a conversation of the project here.
fn actor(db: &Db, app: &App, is_agent: bool, thread: ThreadId, kept: &Kept) -> Result<Actor> {
    let thread = db.get::<Thread>(thread)?;
    let config = talk::config(db, thread.id)?;
    let is_of = thread.project_id.is_some_and(|id| id.to_string() == kept.project);
    if !is_of || thread.archived || config.mode == Mode::Off || !config.remote {
        refuse!("{NO_SOURCE}");
    }
    let sides = held::sides(db, thread.id)?;
    if !sides.is_empty() && !sides.iter().any(|side| side.shared == kept.shared.id) {
        refuse!("shared file policy: expected this worker association");
    }
    let project = kept.local().clone();
    if !is_agent {
        return Ok(Actor::Human { project });
    }
    tier::check_sender(db, None, &thread)?;
    let ThreadRef { project, thread_id, address } = ThreadRef::new(project, thread.id.into());
    debug_assert_eq!(address.core_id, app.keys.id);
    Ok(Actor::Agent { project, thread_id, address, agent: talk::agent(&thread) })
}

pub fn routes(routes: &mut Routes) {
    routes.read::<List>(list);
    routes.read::<Get>(|view, scope| {
        let kept = get(view, &scope.shared_project_id)?;
        actor(view, view.app, view.caller.is_agent(), scope.thread_id, &kept)?;
        seen(view, view.app, kept)
    });
    routes.call::<Offer, _>(owner::offer);
    routes.call::<Decide, _>(owner::decide);
    routes.call::<Revoke, _>(owner::revoke);
    routes.call::<Configure, _>(owner::configure);
    routes.call::<Threads, _>(look::threads);
    routes.call::<Search, _>(look::search);
    routes.call::<Read, _>(look::read);
    routes.call::<Subscribe, _>(watch::subscribe);
    routes.read::<GetReviewer>(|view, OverridesParams { shared_project_id: id }| Ok(get(view, &id)?.review));
    deeds::routes(routes);
    lent::routes(routes);
    work::routes(routes);
}

/// The core starts, and looks at what they stand on.
pub fn start(tx: &mut Tx) -> Result<()> {
    work::start(tx)?;
    review::start(tx)?;
    settle(tx)
}

/// Tells and asks a contact all that waits for it. Whether it heard the last of it.
pub async fn flush(app: &'static App, contact: &str) -> Result<bool> {
    let _turn = app.contacts.shared.telling.lock(contact.into()).await;
    Ok(queue::flush(app, contact).await? && work::flush(app, contact).await?)
}

/// They are linked again.
pub fn linked(app: &'static App, contact: &str) {
    watch::watch_again(app, contact);
    work::look_again(app, contact);
}

/// A conversation is not what it was.
pub fn thread_changed(tx: &mut Tx, thread: &Thread) -> Result<()> {
    work::thread_changed(tx, thread.id, Some(thread))?;
    watch::thread_changed(tx, thread)
}

/// What a conversation lets its children do changed, or it is gone.
pub fn team_changed(tx: &mut Tx, root: ThreadId) -> Result<()> {
    work::thread_changed(tx, root, None)
}

fn list(view: &View, ThreadParams { thread_id }: ThreadParams) -> Result<Vec<Seen>> {
    let Some(project) = view.get::<Thread>(thread_id)?.project_id else { return Ok(vec![]) };
    let all = of_project(view, project)?.into_iter().map(|kept| {
        actor(view, view.app, view.caller.is_agent(), thread_id, &kept)?;
        seen(view, view.app, kept)
    });
    all.collect()
}

/// What an owner sees of one.
fn seen(db: &Db, app: &App, kept: Kept) -> Result<Seen> {
    let known = find(db, &kept.contact)?;
    let link = known.as_ref().map(|known| super::shown(app, db, known)).transpose()?.map(|contact| contact.link);
    let connection = match link {
        Some(Link::Connected) => Connection::Connected,
        _ if kept.authority == *kept.remote() => Connection::AuthorityUnavailable,
        _ => Connection::Offline,
    };
    let name = known.map_or_else(|| "Contact".into(), |known| known.shown.name);
    let (active_overrides, reviewer) = (lent::count(db, &kept)?, review::status(db, &kept)?);
    let protection = Protection { default_deny: true, active_overrides, reviewer };
    let (local, remote) = (kept.local().clone(), kept.remote().clone());
    let contact = Named { core_id: kept.contact, name };
    Ok(Seen { shared: kept.shared, local, remote, contact, connection, protection })
}

/// Which of its two projects one is, if it is.
fn side_of(kept: &Kept, place: &Place) -> Option<usize> {
    kept.projects.iter().position(|project| project == place)
}

/// The contact of an association, whom its answers come from.
fn known(db: &Db, kept: &Kept) -> Result<Known> {
    find(db, &kept.contact)?.ok_or_else(|| Error::Refused("coreId: contact permission revoked".into()))
}
