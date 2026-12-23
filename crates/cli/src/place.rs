//! Where an agent is: `where`.

use crate::boite::{Boite, Said};
use anyhow::Result;
use api::{agent::Where, threads::ThreadParams};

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
