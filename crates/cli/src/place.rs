//! Where an agent is, and what is around it: `where`, `state`.

use crate::boite::{Boite, Said};
use anyhow::Result;
use api::{
    agent::{InboxRow, Reading, State, StateParams, Where},
    threads::ThreadParams,
};

pub async fn here(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let place = boite.call::<Where>(ThreadParams { thread_id: boite.thread()? }).await?;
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
