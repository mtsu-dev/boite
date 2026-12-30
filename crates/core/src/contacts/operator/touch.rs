//! Those a conversation writes to whatever is opened: it met them already.

use crate::{
    contacts::{relations, remote::reached, requests},
    error::Result,
    store::View,
};
use api::{
    ThreadId, Time,
    contacts::{Bot, Direction, Outcome, Relation},
    letters::{Correspondent, Mode},
    talk::Contact,
    threads::ThreadStatus,
};

/// The conversations of contacts that one here writes to whatever is opened: those it is in touch with. The Operator
/// answers for all, so it has every one of those, whoever waits for its answer, and the Operators of the others.
pub fn in_touch(view: &View, thread: ThreadId) -> Result<Vec<Contact>> {
    let reached = reached(view, thread)?;
    let is_operator = super::is_it(view, thread)?;
    let is_its = |one: &Relation| is_operator || one.local.thread_id == thread;
    let mut found = vec![];
    for one in relations::all(view)?.into_iter().filter(is_its) {
        found.push(met(one.contact, one.remote, one.created_at));
    }
    let requests = requests::all(view)?.into_iter().map(|one| one.shown).collect::<Vec<_>>();
    // With one that another machine of the group is linked to, by what the answer said of it.
    for one in requests.iter().filter_map(|one| one.relation.clone()).filter(is_its) {
        if reached.iter().any(|known| known.joined.iter().any(|joined| joined.id == one.id)) {
            found.push(met(one.contact, one.remote, one.created_at));
        }
    }
    if is_operator {
        for one in requests {
            if one.direction == Direction::In && one.status == Outcome::Pending {
                found.push(met(one.contact, one.from, one.created_at));
            }
        }
        for known in &reached {
            let Some(Bot { thread_id, title }) = known.shown.bot.clone() else { continue };
            let there = Correspondent {
                core_id: known.core_id.clone(),
                thread_id: thread_id.parse().map_err(anyhow::Error::msg::<String>)?,
                title,
                machine: known.name.clone(),
                resources: String::new(),
                status: ThreadStatus::Idle,
                mode: Mode::Brief,
                project: None,
                agent: None,
                branch: None,
                shared_thread: None,
            };
            found.push(met(known.name.clone(), there, known.added_at));
        }
    }
    found.retain(|one| reached.iter().any(|known| known.core_id == one.core_id));
    Ok(found)
}

/// One that is known by what it said when the two met.
fn met(machine: String, there: Correspondent, active_at: Time) -> Contact {
    Contact {
        core_id: there.core_id,
        thread_id: there.thread_id,
        title: there.title,
        machine,
        resources: there.resources,
        status: there.status,
        mode: there.mode,
        project: there.project,
        agent: there.agent.unwrap_or_default(),
        branch: there.branch,
        active_at: Some(active_at),
        last_completed_at: None,
        project_archived: false,
        away: None,
        paused: false,
        shared_thread: None,
    }
}
