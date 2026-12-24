//! Worktrees that go again, for nobody ever got them.

use super::{CHECKOUT, gate, listed, make::Made};
use crate::{App, error::Result, git::Git};
use std::{fs, path::Path, time::Duration};
use tokio::time::{sleep, timeout};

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
        clear(git, &made.path).await?;
    } else if folder.exists() {
        git.run(["worktree", "remove", &made.path]).await?;
    }
    // The repository may be gone, and its branch with it.
    let _ = git.ask(["update-ref", "-d", &format!("refs/heads/{}", made.branch), &made.start.commit]).await;
    Ok(())
}

/// Takes one away whose files are not all there.
pub(super) async fn clear(git: &Git, path: &str) -> Result<()> {
    if git.ask(["worktree", "remove", "--force", "--force", path]).await?.is_none() {
        tokio::fs::remove_dir_all(path).await?;
        git.run(["worktree", "unlock", path]).await?;
        git.run(["worktree", "prune"]).await?;
    }
    Ok(())
}

/// Whether git has yet to put files there: it locks a worktree until it has them all.
pub fn is_part(folder: &Path) -> bool {
    let link = fs::read_to_string(folder.join(".git")).unwrap_or_default();
    let Some(own) = link.trim_end().strip_prefix("gitdir: ") else { return false };
    fs::read_to_string(folder.join(own).join("locked")).is_ok_and(|why| why.trim_end() == "initializing")
}

/// The same once nobody is at it: git outlives a core that crashed, and then has the rest or gives up.
pub(super) async fn stays_part(folder: &Path) -> bool {
    let over = async {
        while is_part(folder) && host::is_worked_in(folder) {
            sleep(Duration::from_millis(200)).await;
        }
    };
    let _ = timeout(CHECKOUT, over).await;
    is_part(folder)
}
