//! Where an agent is, and what it changed there: `where`, `status`.

use crate::boite::{Boite, Said};
use anyhow::Result;
use api::{
    agent::Where,
    git::{GitChange, GitChangeStatus, Status},
    threads::ThreadParams,
    worktrees::Start,
};

pub async fn here(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let place = boite.call::<Where>(ThreadParams { thread_id: boite.thread()? }).await?;
    let mut lines = vec![
        format!("thread: {}", place.thread_id),
        format!("title: {}", place.title),
        format!("project: {}", place.project_path.as_deref().unwrap_or("(none)")),
        format!("cwd: {}", place.cwd),
        format!("branch: {}", place.branch.as_deref().unwrap_or("(none)")),
        format!("worktree: {}", if place.worktree { "yes" } else { "no" }),
    ];
    if let Some(Start { commit, fallback, diverged }) = &place.worktree_start {
        lines.push(format!("created from: {commit}"));
        let diverged = if *diverged == Some(true) { " (diverged)" } else { "" };
        lines.extend(fallback.as_ref().map(|used| format!("remote refresh failed at creation, used {used}{diverged}")));
    }
    lines.push(format!("agent: {} {}", place.provider_id, place.model));
    Said::new(lines, &place)
}

pub async fn status(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let status = boite.call::<Status>(ThreadParams { thread_id: boite.thread()? }).await?;
    let mut lines = vec![format!("branch: {}", status.branch.as_deref().unwrap_or("(detached)"))];
    let upstream = |name| format!("upstream: {name} +{} -{}", status.ahead, status.behind);
    lines.extend(status.upstream.as_ref().map(upstream));
    lines.push(format!("changes: {}", status.changes.len()));
    lines.extend(status.changes.iter().map(change));
    Said::new(lines, &status)
}

fn change(GitChange { path, status, old_path, staged, additions, deletions }: &GitChange) -> String {
    let letter = match status {
        GitChangeStatus::Added => 'A',
        GitChangeStatus::Modified => 'M',
        GitChangeStatus::Deleted => 'D',
        GitChangeStatus::Renamed => 'R',
        GitChangeStatus::Copied => 'C',
        GitChangeStatus::Untracked => '?',
        GitChangeStatus::Conflict => 'U',
    };
    let counts = additions.map(|added| format!(" +{added} -{}", deletions.unwrap_or_default()));
    let from = old_path.as_ref().map(|old| format!(" (from {old})"));
    let mark = if *staged { '*' } else { ' ' };
    format!("{letter}{mark} {path}{}{}", counts.unwrap_or_default(), from.unwrap_or_default())
}
