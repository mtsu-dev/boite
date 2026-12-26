//! Files that look like secrets, and that the owner lends to the other side all the same: one file each, for some time,
//! to be read in the closed room of one job or of every conversation that works for them in the project. Another file in
//! its place is not lent, and nothing of the association is once either owner changed what it lets happen.

use super::{Kept, deeds, deeds::What, get, queue::once};
use crate::{
    contacts::shared::work,
    error::{Error, Result, refuse},
    protected,
    router::Routes,
    store::{Db, Row, Tx, View},
    words::text,
};
use api::{
    DONE, Done, ProjectId, RequestId, Time,
    projects::Project,
    shared::{Action, Lend, Override, OverrideParams, Overrides, OverridesParams, TakeBack, TakeBackParams, Use},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::PathBuf;

/// A file that is lent, with what only this side knows of it.
#[derive(Serialize, Deserialize)]
struct Lent {
    #[serde(flatten, deserialize_with = "api::apart")]
    shown: Override,
    /// The folder it is in.
    root: PathBuf,
    /// The very file that was meant.
    identity: String,
    /// What the owner here let happen as it was lent.
    revision: u64,
}

impl Row for Lent {
    const TABLE: &'static str = "shared_lent";
    const NAME: &'static str = "file lent";
    type Id = String;

    fn id(&self) -> String {
        self.shown.id.clone()
    }
}

impl Lent {
    fn is_live(&self, kept: &Kept, now: Time) -> bool {
        let Override { revoked_at, expires_at, .. } = &self.shown;
        revoked_at.is_none() && *expires_at > now && self.revision == kept.given().revision
    }

    fn is_there(&self) -> bool {
        protected::identity(&self.root, &self.shown.path).as_ref() == Some(&self.identity)
    }
}

/// One that the Boite before this one lent.
#[derive(Deserialize)]
pub struct Former {
    value: Override,
    root: PathBuf,
    identity: String,
    revision: u64,
}

impl Former {
    pub fn shared(&self) -> &str {
        &self.value.shared_project_id
    }

    pub fn take_over(self, tx: &mut Tx) -> Result<()> {
        let Self { value: shown, root, identity: before, revision } = self;
        if tx.find::<Kept>(shown.shared_project_id.clone())?.is_none() {
            return Ok(());
        }
        // That Boite wrote the path in front in its own way. What follows it says which file it is.
        let of = |identity: &str| identity.rsplitn(6, '|').take(5).map(String::from).collect::<Vec<_>>();
        let now = protected::identity(&root, &shown.path).filter(|now| of(now) == of(&before));
        tx.put(&Lent { shown, root, identity: now.unwrap_or(before), revision })
    }
}

pub fn routes(routes: &mut Routes) {
    routes.read::<Overrides>(|view: &View, OverridesParams { shared_project_id: id }| {
        get(view, &id)?;
        Ok(all(view, &id)?.into_iter().map(|lent| lent.shown).collect())
    });
    routes.write::<Lend>(lend);
    routes.write::<TakeBack>(take_back);
}

fn all(db: &Db, shared: &str) -> Result<Vec<Lent>> {
    db.rows("WHERE shared = ?1 ORDER BY rowid", [shared])
}

fn lend(tx: &mut Tx, OverrideParams { shared_project_id: id, lent, request_id }: OverrideParams) -> Result<Override> {
    let kept = get(tx, &id)?;
    kept.check_active(tx)?;
    let id = once(tx, &format!("file-override:{id}"), &request_id, &json!([id, lent]), |tx| {
        let path = text("override.path", &lent.path, 4096, true)?;
        let is_distinct = lent.actions.iter().enumerate().all(|(at, action)| !lent.actions[..at].contains(action));
        if lent.actions.is_empty() || !is_distinct || lent.actions.contains(&Use::Execute) {
            let wanted = "expected read or publish; execute has no selective isolation boundary";
            return Err(Error::Invalid(format!("override.actions: {wanted}")));
        }
        if lent.expires_at <= tx.now {
            return Err(Error::Invalid("override.expiresAt: expected a future timestamp".into()));
        }
        let reason = text("override.reason", &lent.reason, 500, true)?;
        let root = root(tx, &kept, lent.job_id.as_deref())?;
        let Some(identity) = protected::identity(&root, &path) else {
            refuse!(
                "shared file policy: override.path must be an existing exact file inside the selected host checkout"
            );
        };
        let shown = Override {
            id: format!("sfo_{}", RequestId::new()),
            shared_project_id: kept.shared.id.clone(),
            path,
            actions: lent.actions.clone(),
            job_id: lent.job_id.clone(),
            reason,
            expires_at: lent.expires_at,
            revoked_at: None,
        };
        tx.put(&Lent { shown: shown.clone(), root, identity, revision: kept.given().revision })?;
        noted(tx, &kept, What::Lent, &shown)?;
        Ok(shown.id)
    })?;
    Ok(tx.get::<Lent>(id)?.shown)
}

/// The folder that a file is lent in: that of a job, or the project.
fn root(db: &Db, kept: &Kept, job: Option<&str>) -> Result<PathBuf> {
    let root = match job {
        Some(job) => work::checkout(db, &kept.shared.id, job)?,
        None => {
            let project = kept.project.parse::<ProjectId>().ok().map(|id| db.get::<Project>(id)).transpose()?;
            project.map(|project| PathBuf::from(project.path))
        }
    };
    match root.map(|root| (protected::plain(&root), root)) {
        Some((Some(root), _)) => Ok(root),
        _ => refuse!("override.jobId: expected a captured job of this association on this host"),
    }
}

/// What the owner did with a file is said with the rest, and holds from now on.
fn noted(tx: &mut Tx, kept: &Kept, what: What, shown: &Override) -> Result<()> {
    let who = api::shared::Actor::Human { project: kept.local().clone() };
    deeds::record(tx, kept, &who, Action::File, what, shown.job_id.as_deref())?;
    super::watch::changed(tx, kept, &[api::shared::Kind::Access]);
    protected::check_lent(tx);
    Ok(())
}

fn take_back(tx: &mut Tx, TakeBackParams { shared_project_id: id, override_id }: TakeBackParams) -> Result<Done> {
    let kept = get(tx, &id)?;
    let found = tx.find::<Lent>(override_id)?.filter(|lent| lent.shown.shared_project_id == id);
    let Some(mut lent) = found else { refuse!("overrideId: expected a host override of this association") };
    if lent.shown.revoked_at.is_none() {
        lent.shown.revoked_at = Some(tx.now);
        tx.put(&lent)?;
        noted(tx, &kept, What::TakenBack, &lent.shown)?;
    }
    Ok(DONE)
}

/// How many files are lent at this moment.
pub fn count(db: &Db, kept: &Kept) -> Result<usize> {
    if !kept.is_active(db)? {
        return Ok(0);
    }
    let now = Time::now();
    Ok(all(db, &kept.shared.id)?.iter().filter(|lent| lent.is_live(kept, now) && lent.is_there()).count())
}

/// What may be read in a folder where a conversation works for the other side.
pub fn reads(db: &Db, kept: &Kept, job: Option<&str>, root: &std::path::Path) -> Result<Vec<protected::Read>> {
    if !kept.is_active(db)? {
        return Ok(vec![]);
    }
    let now = Time::now();
    let is_for = |lent: &Lent| {
        let of = lent.shown.job_id.as_deref();
        lent.root == root && lent.shown.actions.contains(&Use::Read) && (of.is_none() || of == job)
    };
    let live = all(db, &kept.shared.id)?.into_iter().filter(|lent| lent.is_live(kept, now) && is_for(lent));
    // One that is another file by now is left out: it would keep the room shut for everything else.
    let live = live.filter(Lent::is_there);
    let read =
        |Lent { shown, identity, .. }: Lent| protected::Read { path: shown.path, identity, until: shown.expires_at };
    Ok(live.map(read).collect())
}
