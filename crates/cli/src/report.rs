//! `boite report` and `boite incidents`: what went wrong in the project of a thread, for its agents and its owner.

use crate::{
    args::{Args, listed},
    boite::{Boite, Said, word},
    usage,
};
use anyhow::{Result, anyhow};
use api::{
    ThreadId,
    incidents::{
        Create, CreateParams, Incident, IncidentStatus, List, ListParams, Oneself, Scope, Update, UpdateParams,
    },
};
use serde::de::DeserializeOwned;

const TITLE: &str =
    "report needs a title: boite report \"<what broke>\" [--body <text>] [--priority P0..P3] [--tag <t>]";

pub async fn report(boite: Boite) -> Result<Said> {
    let args = &boite.args;
    let title = boite.text(0, TITLE)?.trim().to_string();
    let priority = args.text("--priority").map(str::to_uppercase);
    let asked = CreateParams {
        scope: scope(&boite)?,
        title,
        body: args.text("--body").map(Into::into),
        priority: priority.map(|named| one_of("--priority", &named, "P0, P1, P2, P3")).transpose()?,
        tags: tags(args),
        fingerprint: args.text("--fingerprint").map(Into::into),
    };
    let created = boite.call::<Create>(asked).await?;
    let what = if created.duplicate { "reported again" } else { "reported" };
    Said::new([format!("{what}: {}", row(&created.incident))], &created)
}

pub async fn list(boite: Boite) -> Result<Said> {
    if let Some(action) = boite.args.words.first().filter(|word| *word != "list") {
        usage!("incidents: unknown action {action}; list, show, take, release, resolve, reopen or note");
    }
    boite.no_more_than(1)?;
    let status = |name: &str| one_of("--status", &name.replace('-', "_"), "a list of open, in_progress, resolved");
    let args = &boite.args;
    let asked = ListParams {
        scope: scope(&boite)?,
        status: args.text("--status").map(|all| listed(all).map(status).collect::<Result<_>>()).transpose()?,
        query: args.text("--query").map(Into::into),
        tags: tags(args),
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
    let Some(incident) = found else { usage!("no incident !{id} in this project") };
    let mut lines = vec![row(&incident), format!("reported by {} on {}", incident.reporter.label, incident.machine)];
    if !incident.body.is_empty() {
        lines.extend([String::new(), incident.body.clone()]);
    }
    if let Some(resolution) = &incident.resolution {
        lines.extend([String::new(), format!("resolved by {}: {}", resolution.by.label, resolution.text)]);
    }
    lines.push(String::new());
    for entry in &incident.history {
        let mut line = format!("{} {} {}", entry.at.iso(), entry.actor.label, word(&entry.action));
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
    change(boite, |boite| Ok(UpdateParams { note: Some(why(boite, "text")?), ..UpdateParams::default() })).await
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
    // An agent knows its project by name, and reads here what to give instead.
    let read = |id: &str| id.parse().map_err(|why: String| anyhow!("--project: {why}; boite projects lists them"));
    let project_id = boite.args.text("--project").map(read).transpose()?;
    let thread_id: Option<ThreadId> = match project_id {
        Some(_) if boite.agent.is_none() && !boite.args.has("--thread") => None,
        _ => Some(boite.thread()?),
    };
    Ok(Scope { thread_id, project_id })
}

fn number(boite: &Boite) -> Result<u32> {
    let word = boite.args.words.first().map_or("nothing", String::as_str);
    match word.strip_prefix('!').unwrap_or(word).parse() {
        Ok(id) if id > 0 => boite.no_more_than(1).map(|()| id),
        _ => usage!("incidents needs an incident number such as 12 or !12, not {word}"),
    }
}

fn why(boite: &Boite, what: &str) -> Result<String> {
    match boite.args.text("--why").or(boite.args.text("--note")) {
        Some(why) => Ok(why.into()),
        None => usage!("{} needs --why <{what}>", boite.called),
    }
}

fn one_of<T: DeserializeOwned>(option: &str, named: &str, among: &str) -> Result<T> {
    match serde_json::from_value(named.into()) {
        Ok(one) => Ok(one),
        Err(_) => usage!("{option} is {among}, not {named}"),
    }
}

/// Each `--tag` names one, or several with commas between.
fn tags(args: &Args) -> Option<Vec<String>> {
    let tags: Vec<_> = args.all("--tag").flat_map(listed).map(String::from).collect();
    (!tags.is_empty()).then_some(tags)
}
