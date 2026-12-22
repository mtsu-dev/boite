//! Where an agent is, and what is around it: `where`, `projects`, `settings`, `state`.

use crate::commands::{Boite, Said};
use anyhow::{Context, Result};
use api::{
    Empty,
    agent::{InboxRow, Known, OwnParams, Projects, Reading, State, StateParams, Where},
    projects::{Add, AddParams, List, Project},
    settings,
};

pub async fn here(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let place = boite.call::<Where>(OwnParams { thread_id: boite.thread()? }).await?;
    let lines = [
        format!("thread: {}", place.thread_id),
        format!("title: {}", place.title),
        format!("project: {}", place.project_path.as_deref().unwrap_or("(none)")),
        format!("cwd: {}", place.cwd),
        format!("branch: {}", place.branch.as_deref().unwrap_or("(none)")),
        format!("worktree: {}", if place.worktree { "yes" } else { "no" }),
        format!("agent: {} {}", place.provider_id, place.model),
    ];
    Said::new(lines, &place)
}

pub async fn projects(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let line = |id: String, name: &str, path: &str, repository: bool, current: bool| {
        let (here, git) = (if current { " (this thread)" } else { "" }, if repository { "" } else { " no-git" });
        format!("{id} {name:?} {path}{here}{git}")
    };
    if let Some(thread_id) = boite.agent {
        let known = boite.call::<Projects>(OwnParams { thread_id }).await?;
        let shown = |Known { id, name, path, repository, current, .. }: &Known| {
            line(id.to_string(), name, path, *repository, *current)
        };
        return Said::new(known.iter().map(shown), &known);
    }
    let mut all = boite.call::<List>(Empty {}).await?;
    all.retain(|project| project.archived != Some(true));
    let shown =
        |Project { id, name, path, repository, .. }: &Project| line(id.to_string(), name, path, *repository, false);
    Said::new(all.iter().map(shown), &all)
}

pub async fn add(boite: Boite) -> Result<Said> {
    let folder = std::path::absolute(boite.rest(0, "a folder")?)?.to_string_lossy().into_owned();
    let name = boite.args.text("--name").map(Into::into);
    let project = boite.call::<Add>(AddParams { path: folder, name }).await?;
    let lines = [
        format!("project: {}", project.id),
        format!("name: {}", project.name),
        format!("path: {}", project.path),
        format!("git: {}", if project.repository { "yes" } else { "no" }),
    ];
    Said::new(lines, &project)
}

pub async fn settings(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let mut all = serde_json::to_value(boite.call::<settings::Get>(Empty {}).await?)?;
    let all = all.as_object_mut().context("the settings are not an object")?;
    if let Some(key) = boite.args.words.first() {
        all.retain(|name, _| name == key);
        if all.is_empty() {
            anyhow::bail!("there is no setting {key}: boite settings lists them");
        }
    }
    Said::new(all.iter().map(|(name, value)| format!("{name} {value}")), all)
}

/// One part of what the user sees, or all that this version keeps.
pub async fn state(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let domains = match boite.args.words.first() {
        Some(domain) => vec![domain.clone()],
        None => vec!["version".into(), "inbox".into()],
    };
    let (mut lines, mut read) = (vec![], vec![]);
    for domain in domains {
        let reading = boite.call::<State>(StateParams { thread_id: boite.thread().ok(), domain }).await?;
        match &reading {
            Reading::Version { version } => lines.extend([
                format!("version: {}", version.version),
                format!("channel: {}", version.channel),
                format!("platform: {} {}", version.platform, version.arch),
            ]),
            Reading::Inbox { inbox } if inbox.is_empty() => {
                lines.push("inbox on this machine: nothing needs the user".into());
            }
            Reading::Inbox { inbox } => {
                lines.push("inbox on this machine:".into());
                lines.extend(inbox.iter().map(row));
            }
        }
        read.push(reading);
    }
    match &read[..] {
        [one] => Said::new(lines, one),
        all => Said::new(lines, &all),
    }
}

fn row(InboxRow { thread_id, title, project, kind, section, .. }: &InboxRow) -> String {
    let section = if section == "needs" { "needs you" } else { "update" };
    let project = project.as_ref().map(|name| format!(" in {name}")).unwrap_or_default();
    format!("{thread_id} {section}: {kind}, {title:?}{project}")
}
