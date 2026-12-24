//! What a watch of a pull request and an incident tell the triggers of their project.

use super::{all, may_wake, waiting::caught};
use crate::{error::Result, mochis::of_thread, pulls::address::Address, settings::settings, store::Tx, token, turns};
use api::{
    ProjectId, ThreadId,
    incidents::{Action, Incident},
    threads::Thread,
    triggers::{Event, Incident as Changed, Moment, Pull, Source, Trigger},
};
use serde_json::json;

/// The triggers that may wake somebody for something in a project.
fn awake(tx: &Tx, project: ProjectId) -> Result<Vec<Trigger>> {
    let mut found = vec![];
    for trigger in all(tx)? {
        if trigger.own.source.project() == Some(project) && may_wake(tx, &trigger)? {
            found.push(trigger);
        }
    }
    Ok(found)
}

/// What a watch of a conversation found, each with what tells it from the same thing at another time. Several
/// conversations may watch one pull request: it is news once.
pub fn of_pull(tx: &mut Tx, thread: ThreadId, url: &str, found: &[(Moment, String)]) -> Result<()> {
    if found.is_empty() {
        return Ok(());
    }
    let (project, address) = (tx.get::<Thread>(thread)?.project_id, Address::of(url));
    let (Some(project), Some(Address { repository, number })) = (project, address) else { return Ok(()) };
    let wanted: Vec<_> = awake(tx, project)?
        .into_iter()
        .filter_map(|trigger| match &trigger.own.source {
            Source::Pr { events, .. } => Some((events.clone(), trigger)),
            Source::Webhook | Source::File { .. } | Source::Mail { .. } | Source::Incidents { .. } => None,
        })
        .collect();
    let mut fresh = vec![];
    for (moment, key) in found {
        if !wanted.iter().any(|(events, _)| events.contains(moment)) {
            continue;
        }
        // The Boite before this one counted the moment of a merge in milliseconds, and may have told of it.
        let merged = "SELECT CAST(unixepoch(?1) * 1000 AS TEXT)";
        let merged = if *moment == Moment::Merged { tx.one::<Option<String>>(merged, [key])?.flatten() } else { None };
        let key = merged.as_ref().unwrap_or(key);
        let what = json!([project, repository.host, repository.path.to_lowercase(), number, moment, key]);
        let name = format!("pull:{}", token::hash(what.to_string()));
        if turns::made::<String>(tx, Some(&name))?.is_none() {
            turns::remember(tx, Some(&name), "")?;
            fresh.push(*moment);
        }
    }
    for (events, trigger) in wanted {
        let events: Vec<_> = events.into_iter().filter(|event| fresh.contains(event)).collect();
        if !events.is_empty() {
            let event = Event::Pr { first: Pull { events, url: url.into() }, additional: vec![] };
            caught(tx, &trigger, event, vec![])?;
        }
    }
    Ok(())
}

/// What a mochi changes itself never wakes it: it would go round for ever.
pub fn of_incident(tx: &mut Tx, incident: &Incident, change: Action, critical: bool) -> Result<()> {
    if !settings(tx)?.incidents {
        return Ok(());
    }
    let thread = incident.history.last().and_then(|last| last.actor.thread_id);
    let by = thread.map(|thread| of_thread(tx, thread)).transpose()?.flatten().map(|mochi| mochi.profile.id);
    for trigger in awake(tx, incident.project_id)? {
        let Source::Incidents { project_id, critical_only } = trigger.own.source else { continue };
        if by == Some(trigger.own.agent_id) || critical_only && !critical {
            continue;
        }
        let Incident { id, status, priority, .. } = *incident;
        let incidents = vec![Changed { id, change, status, priority, critical }];
        caught(tx, &trigger, Event::Incidents { project_id, incidents, more: 0 }, vec![])?;
    }
    Ok(())
}
