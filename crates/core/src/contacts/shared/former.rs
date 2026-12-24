//! The associations of the Boite before this one, with all that waits in them. They go on as they were on both sides:
//! nobody agrees to anything again, and what was asked there once is not done a second time.

use super::{Kept, lent, owner::close, queue, settle, work};
use crate::{
    error::{Result, log},
    store::Tx,
};
use api::{
    ThreadId,
    shared::{Asked, Deed, ReviewConfig, Route, Shared, Verdict},
};
use serde_json::Value;
use std::collections::BTreeMap;

pub struct Former {
    /// Each with the contact, and the project here.
    pub associations: Vec<(Shared, String, String)>,
    /// The conversation whose profiles the other side may take.
    pub hosts: BTreeMap<String, ThreadId>,
    pub reviewers: BTreeMap<String, ReviewConfig>,
    /// What the other side has yet to hear of each, in order.
    pub queue: Vec<(String, Asked)>,
    /// What was asked under a name, by whom, and what came of it.
    pub receipts: Vec<(String, String, Value)>,
    pub jobs: Vec<work::Former>,
    pub lent: Vec<lent::Former>,
    /// What was done, under which decisions it is still to be looked at, and what was found.
    pub deeds: Vec<(Deed, Option<String>, Option<String>)>,
    pub verdicts: Vec<Verdict>,
}

impl Former {
    /// Leaves out what did not move there since, by the names of associations and of jobs. What was asked and what was
    /// done is a log, and what is new in it comes whatever else does.
    pub fn only(mut self, association: impl Fn(&str) -> bool, job: impl Fn(&str) -> bool) -> Self {
        self.associations.retain(|(shared, ..)| association(&shared.id));
        self.queue.retain(|(id, _)| association(id));
        self.lent.retain(|lent| association(lent.shared()));
        self.jobs.retain(|it| job(&it.name()));
        self
    }
}

/// Of one that is here already, what is there counts, and what waits for the other side is what waits there.
pub fn take_over(tx: &mut Tx, former: Former) -> Result<()> {
    let Former { associations, mut hosts, mut reviewers, .. } = former;
    let me = tx.app.keys.id.clone();
    let mut told = vec![];
    for (shared, contact, project) in associations {
        let Some(own) = (0..2).find(|side| shared.projects[*side].core_id == me) else {
            log!("import: an association stays there: neither of its projects is on this machine");
            continue;
        };
        let (host, review) = (hosts.remove(&shared.id), reviewers.remove(&shared.id).unwrap_or_default());
        let mut kept = Kept { shared, own, contact, project, opened: None, host, review };
        if let Some(here) = tx.find::<Kept>(kept.shared.id.clone())? {
            if outdo(&mut kept, &here) {
                told.push(kept.shared.id.clone());
            }
            queue::forget(tx, &kept.shared.id)?;
            tx.execute("DELETE FROM shared_lent WHERE shared = ?1", [&kept.shared.id])?;
        }
        kept.opened = kept.grant(tx)?;
        tx.put(&kept)?;
    }
    for (id, asked) in former.queue {
        let Some(kept) = tx.find::<Kept>(id)? else { continue };
        let route = Some(Route { source: kept.local().clone(), target: kept.remote().clone() });
        queue::put(tx, &kept, &Asked { route, ..asked })?;
    }
    for id in told {
        queue::add_access(tx, &super::get(tx, &id)?)?;
    }
    for (actor, request, answer) in former.receipts {
        queue::remember(tx, &actor, &request, answer.as_str().unwrap_or_default())?;
    }
    former.jobs.into_iter().try_for_each(|job| job.take_over(tx))?;
    former.lent.into_iter().try_for_each(|lent| lent.take_over(tx))?;
    let sql = "INSERT OR IGNORE INTO shared_verdicts (id, shared, data)
        SELECT ?1, id, ?3 FROM shared_projects WHERE id = ?2";
    for verdict in former.verdicts {
        tx.execute(sql, (&verdict.id, &verdict.shared_project_id, serde_json::to_string(&verdict)?))?;
    }
    // One that was looked at there needs no look here.
    let sql = "INSERT INTO shared_deeds (id, shared, data, waits, verdict)
        SELECT ?1, id, ?3, ?4, ?5 FROM shared_projects WHERE id = ?2
        ON CONFLICT (id) DO UPDATE SET waits = NULL, verdict = excluded.verdict
          WHERE excluded.waits IS NULL AND shared_deeds.waits IS NOT NULL";
    for (deed, waits, verdict) in former.deeds {
        let data = serde_json::to_string(&deed)?;
        tx.execute(sql, (&deed.id, &deed.shared_project_id, data, waits, verdict))?;
    }
    settle(tx)
}

/// The other side goes by the count of what it is given, and takes nothing with one that it had. So what comes from
/// there counts on from `here`, and is told to it. What it gives is the last that it said to either.
fn outdo(kept: &mut Kept, here: &Kept) -> bool {
    let (own, other) = (kept.own, 1 - kept.own);
    if here.access[other].revision > kept.access[other].revision {
        kept.shared.access[other] = here.access[other].clone();
    }
    let is_older = here.access[own].revision >= kept.access[own].revision && here.access[own] != kept.access[own];
    if is_older {
        kept.shared.access[own].revision = here.access[own].revision + 1;
    }
    is_older
}

/// One that is there no more ends as one that the owner takes back, and leaves nothing.
pub fn gone(tx: &mut Tx, id: &str) -> Result<()> {
    let Some(mut kept) = tx.find::<Kept>(id.into())? else { return Ok(()) };
    close(tx, &mut kept)?;
    queue::forget(tx, id)?;
    for table in ["shared_lent", "shared_jobs", "shared_deeds", "shared_verdicts"] {
        tx.execute(&format!("DELETE FROM {table} WHERE shared = ?1"), [id])?;
    }
    tx.remove::<Kept>(id.into()).map(drop)
}
