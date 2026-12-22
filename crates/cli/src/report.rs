//! `boite report` and `boite incidents`: what went wrong in the project of a thread, for its agents and its owner.

use crate::commands::{Boite, Said};
use anyhow::{Context, Result, bail};
use api::{
    ThreadId,
    incidents::{
        Create, CreateParams, Incident, IncidentStatus, List, ListParams, Oneself, Scope, Update, UpdateParams,
    },
};
use serde::de::DeserializeOwned;

pub async fn report(boite: Boite) -> Result<Said> {
    let args = &boite.args;
    let title = boite.rest(0, "a title: what broke")?;
    let priority = args.text("--priority").map(str::to_uppercase);
    let asked = CreateParams {
        scope: scope(&boite)?,
        title,
        body: args.text("--body").map(Into::into),
        priority: priority.map(|named| one_of("--priority", &named, "P0, P1, P2 or P3")).transpose()?,
        tags: args.text("--tag").map(|tags| listed(tags).collect()),
        fingerprint: args.text("--fingerprint").map(Into::into),
    };
    let created = boite.call::<Create>(asked).await?;
    let what = if created.duplicate { "reported again" } else { "reported" };
    Said::new([format!("{what}: {}", row(&created.incident))], &created)
}

pub async fn list(boite: Boite) -> Result<Said> {
    if let Some(action) = boite.args.words.first().filter(|word| *word != "list") {
        bail!("unknown action {action}: incidents takes list, show, take, release, resolve, reopen or note");
    }
    boite.no_more_than(1)?;
    let status = |name: String| one_of("--status", &name.replace('-', "_"), "open, in_progress or resolved");
    let args = &boite.args;
    let asked = ListParams {
        scope: scope(&boite)?,
        status: args.text("--status").map(|all| listed(all).map(status).collect::<Result<_>>()).transpose()?,
        query: args.text("--query").map(Into::into),
        tags: args.text("--tag").map(|tags| listed(tags).collect()),
        ..ListParams::default()
    };
    let found = boite.call::<List>(asked).await?;
    let counts = found.counts;
    let head =
        format!("incidents: {} open, {} in progress, {} resolved", counts.open, counts.in_progress, counts.resolved);
    Said::new([head].into_iter().chain(found.incidents.iter().map(row)), &found)
}

pub async fn show(boite: Boite) -> Result<Said> {
    let id = number(&boite)?;
    let asked = ListParams { scope: scope(&boite)?, ids: Some(vec![id]), ..ListParams::default() };
    let found = boite.call::<List>(asked).await?.incidents.pop();
    let incident = found.with_context(|| format!("no incident !{id} in this project"))?;
    let mut lines = vec![row(&incident), format!("reported by {} on {}", incident.reporter.label, incident.machine)];
    if !incident.body.is_empty() {
        lines.extend([String::new(), incident.body.clone()]);
    }
    if let Some(resolution) = &incident.resolution {
        lines.extend([String::new(), format!("resolved by {}: {}", resolution.by.label, resolution.text)]);
    }
    lines.push(String::new());
    for entry in &incident.history {
        let action = serde_json::to_value(entry.action)?;
        let mut line = format!("{} {} {}", entry.at.iso(), entry.actor.label, action.as_str().unwrap_or_default());
        line.extend(entry.to.iter().map(|to| format!(" {to}")));
        line.extend(entry.note.iter().filter_map(|note| note.lines().next()).map(|note| format!(": {note}")));
        lines.push(line);
    }
    Said::new(lines, &incident)
}

pub async fn take(boite: Boite) -> Result<Said> {
    change(boite, |_| Ok(UpdateParams { assign: Some(Some(Oneself::Itself)), ..UpdateParams::default() })).await
}

pub async fn release(boite: Boite) -> Result<Said> {
    change(boite, |_| Ok(UpdateParams { assign: Some(None), ..UpdateParams::default() })).await
}

pub async fn resolve(boite: Boite) -> Result<Said> {
    change(boite, |boite| {
        let resolution = Some(why(boite, "what was done or found")?);
        Ok(UpdateParams { status: Some(IncidentStatus::Resolved), resolution, ..UpdateParams::default() })
    })
    .await
}

pub async fn reopen(boite: Boite) -> Result<Said> {
    change(boite, |boite| {
        let note = Some(why(boite, "why it is not resolved")?);
        Ok(UpdateParams { status: Some(IncidentStatus::Open), note, ..UpdateParams::default() })
    })
    .await
}

pub async fn note(boite: Boite) -> Result<Said> {
    change(boite, |boite| Ok(UpdateParams { note: Some(why(boite, "the note")?), ..UpdateParams::default() })).await
}

async fn change(boite: Boite, what: impl Fn(&Boite) -> Result<UpdateParams>) -> Result<Said> {
    let (incident_id, scope) = (number(&boite)?, scope(&boite)?);
    let incident = boite.call::<Update>(UpdateParams { incident_id, scope, ..what(&boite)? }).await?;
    Said::new([row(&incident)], &incident)
}

fn row(incident: &Incident) -> String {
    let Incident { id, priority, status, title, tags, reports, .. } = incident;
    let who = incident.assignee.as_ref().map(|actor| format!(" @{}", actor.label)).unwrap_or_default();
    let tags = if tags.is_empty() { String::new() } else { format!(" [{}]", tags.join(", ")) };
    let times = if *reports > 1 { format!(" (x{reports})") } else { String::new() };
    format!("!{id} {priority:?} {status}{who} {title}{tags}{times}")
}

/// The thread of the agent, or what the owner names.
fn scope(boite: &Boite) -> Result<Scope> {
    let project_id = boite.args.value("--project")?;
    let thread_id: Option<ThreadId> = match project_id {
        Some(_) if boite.agent.is_none() && !boite.args.has("--thread") => None,
        _ => Some(boite.thread()?),
    };
    Ok(Scope { thread_id, project_id })
}

fn number(boite: &Boite) -> Result<u32> {
    boite.no_more_than(1)?;
    let word = boite.word(0, "the number of an incident, such as 12")?;
    let id = word.trim_start_matches('!').parse().ok().filter(|id| *id > 0);
    id.with_context(|| format!("an incident has a number such as 12 or !12, not {word}"))
}

fn why(boite: &Boite, what: &str) -> Result<String> {
    boite.args.text("--why").map(Into::into).with_context(|| format!("this needs --why <{what}>"))
}

fn listed(all: &str) -> impl Iterator<Item = String> {
    all.split(',').map(|one| one.trim().to_string()).filter(|one| !one.is_empty())
}

fn one_of<T: DeserializeOwned>(option: &str, named: &str, among: &str) -> Result<T> {
    serde_json::from_value(named.into()).ok().with_context(|| format!("{option} is {among}, not {named}"))
}
