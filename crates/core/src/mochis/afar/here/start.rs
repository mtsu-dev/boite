//! A conversation that a mochi of another machine starts here.

use super::{enter, named};
use crate::{
    App,
    error::{Error, Result, refuse},
    group::Member,
    mochis::{
        afar::{version, wire},
        resident,
    },
    team::far::threads as starts,
};
use api::agent::ThreadLink;
use serde_json::{Value, json};

/// `bot.start`: an ordinary conversation in one of the projects, on the desk of the mochi before its first turn.
pub async fn start(app: &'static App, from: Member, asked: wire::Start) -> Result<Value> {
    let wire::Start { lease, project: wanted, prompt, title, worktree, context, request_id, agent: runs } = asked;
    let (visitor, project) = app.write(|tx| {
        let visitor = enter(tx, &from, lease)?;
        let mut found = named(tx, &visitor.lease, &wanted)?;
        let name = &visitor.lease.name;
        match found.len() {
            1 => Ok((visitor, found.remove(0))),
            0 => {
                let all = if visitor.lease.all { resident::open_projects(tx)? } else { vec![] };
                let all: Vec<_> = all.into_iter().map(|project| project.name).collect();
                let all =
                    if all.is_empty() { String::new() } else { format!("; its projects here are {}", all.join(", ")) };
                refuse!("bot.start.project: {wanted} is not an open project available to {name} here{all}")
            }
            many => {
                let ids: Vec<_> = found.iter().map(|project| project.id.to_string()).collect();
                let wanted = wanted.trim();
                refuse!(
                    "bot.start.project: {many} projects are named {wanted} here; name one by id: {}",
                    ids.join(", ")
                )
            }
        }
    })?;
    let link = ThreadLink {
        thread_id: visitor.lease.thread_id,
        title: visitor.lease.name.clone(),
        project_id: Some(project.id),
        project: Some(project.name.clone()),
        machine: Some(from.card.name.clone()),
    };
    let at = project.id;
    let new = starts::New {
        what: "bot.start",
        by: link,
        is_mochi: true,
        project,
        prompt,
        title,
        worktree,
        context,
        request_id,
        agent: runs,
    };
    let spawned = starts::open(app, &from, new, |tx, id| {
        // A worktree can take longer to make than its owner or the group needs to change their mind.
        let still = visitor.now(tx)?;
        if named(tx, &still.lease, at.as_str())?.is_empty() {
            refuse!("bot.start.project: {wanted} is no longer available to {} here", still.lease.name);
        }
        still.follow(tx, id, true)
    })
    .await?;
    let id = spawned.address.thread_id.thread().ok_or_else(|| Error::missing("conversation", "started"))?;
    app.write(|tx| {
        // It started, whatever became of the project since.
        let Ok((_, thread)) = visitor.clone().steward().led(tx, "bot.start", id) else {
            return Ok(json!(wire::Withdrawn { started: true, withdrawn: true }));
        };
        visitor.follow(tx, id, true)?;
        let mut told = json!(spawned);
        told["row"] = json!(resident::row(tx, &thread)?);
        told["revision"] = json!(version(tx)?);
        Ok(told)
    })
}
