//! Worktrees that go again, for nobody ever got them.

use super::{CHECKOUT, gate, listed, make::Made};
use crate::{App, error::Result, git::Git};
use std::path::Path;
use tokio::fs;

/// Takes one away again that nobody got, with its branch. It stays when there is something in it.
pub async fn undo(app: &'static App, project: &str, made: &Made) -> Result<()> {
    let _alone = gate(app, project).await;
    take_back(&Git::at(project).of_person().within(CHECKOUT), project, made).await
}

pub(super) async fn take_back(git: &Git, project: &str, made: &Made) -> Result<()> {
    let folder = Path::new(&made.path);
    // Git locks one until all its files are there: a core that stopped then left a part of them.
    let own = listed::key(folder);
    let is_part = |one: &listed::Listed| one.key == own && one.locked.as_deref() == Some("initializing");
    if listed::read(project).await.is_ok_and(|all| all.iter().any(is_part)) {
        if git.ask(["worktree", "remove", "--force", "--force", &made.path]).await?.is_none() {
            fs::remove_dir_all(folder).await?;
            git.run(["worktree", "unlock", &made.path]).await?;
            git.run(["worktree", "prune"]).await?;
        }
    } else if folder.exists() {
        git.run(["worktree", "remove", &made.path]).await?;
    }
    // The repository may be gone, and its branch with it.
    let _ = git.ask(["update-ref", "-d", &format!("refs/heads/{}", made.branch), &made.start.commit]).await;
    Ok(())
}
