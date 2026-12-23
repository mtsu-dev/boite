//! The associations of the Boite before this one, with all that waits in them. They go on as they were on both sides:
//! nobody agrees to anything again, and what was asked there once is not done a second time.

use super::{Kept, grant, lent, queue, work};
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

pub fn take_over(tx: &mut Tx, former: Former) -> Result<()> {
    let Former { associations, mut hosts, mut reviewers, .. } = former;
    let me = tx.app.keys.id.clone();
    for (shared, contact, project) in associations {
        let is_own = |side: &usize| shared.projects[*side].core_id == me && shared.projects[*side].owner_core_id == me;
        let Some(own) = (0..2).find(is_own) else {
            log!("import: an association stays there: another machine of the group is linked to its contact");
            continue;
        };
        let (host, review) = (hosts.remove(&shared.id), reviewers.remove(&shared.id).unwrap_or_default());
        let opened = grant(tx, &contact, &project)?;
        tx.put(&Kept { shared, own, contact, project, opened, host, review })?;
    }
    for (id, asked) in former.queue {
        let Some(kept) = tx.find::<Kept>(id)? else { continue };
        let route = Some(Route { source: kept.local().clone(), target: kept.remote().clone() });
        queue::put(tx, &kept, &Asked { route, ..asked })?;
    }
    for (actor, request, answer) in former.receipts {
        queue::remember(tx, &actor, &request, answer.as_str().unwrap_or_default())?;
    }
    former.jobs.into_iter().try_for_each(|job| job.take_over(tx))?;
    former.lent.into_iter().try_for_each(|lent| lent.take_over(tx))?;
    let sql = "INSERT INTO shared_verdicts (id, shared, data)
        SELECT ?1, id, ?3 FROM shared_projects WHERE id = ?2";
    for verdict in former.verdicts {
        tx.execute(sql, (&verdict.id, &verdict.shared_project_id, serde_json::to_string(&verdict)?))?;
    }
    let sql = "INSERT INTO shared_deeds (id, shared, data, waits, verdict)
        SELECT ?1, id, ?3, ?4, ?5 FROM shared_projects WHERE id = ?2";
    for (deed, waits, verdict) in former.deeds {
        let data = serde_json::to_string(&deed)?;
        tx.execute(sql, (&deed.id, &deed.shared_project_id, data, waits, verdict))?;
    }
    Ok(())
}
