//! What the remote of a project has now, for the worktrees that start from it. No person waits for it: it is asked as soon
//! as a new conversation is on their screen, and what is known here has to do when they send before it said a word.

use super::{
    base::{REMOTE, at_remote, known, remote},
    listed::{self, key},
};
use crate::{
    App,
    error::{Result, log},
    git::Git,
};
use api::{ThreadId, projects::Project, threads::Thread, worktrees::Start};
use futures_util::{
    FutureExt,
    future::{BoxFuture, pending},
};
use std::time::Duration;
use tokio::{select, time::sleep};

/// How long what a remote said is good for who does not wait for another answer.
const FRESH: Duration = Duration::from_secs(10);

/// Comes when a person waits. `None` for an agent, whom a turn on an old commit costs more than a moment.
pub type Hurry = Option<BoxFuture<'static, ()>>;

/// Where a new worktree of a project starts: from what its remote has now, else from what is known of it here.
pub(super) async fn newest(app: &'static App, git: &Git, project: &Project, hurry: Hurry) -> Result<Start> {
    let from = remote(git).await?;
    let said = match &from {
        None => None,
        Some(from) => {
            let (said, hurry) = match hurry {
                Some(hurry) => (heard(app, git, project, from).boxed(), hurry),
                None => (ask(app, git, project, from).boxed(), pending().boxed()),
            };
            select! { biased; said = said => said?, () = hurry => None, () = sleep(REMOTE) => None }
        }
    };
    match said {
        Some(commit) => Ok(Start { commit, fallback: None, diverged: None }),
        None => known(git, &project.path, from.as_deref()).await,
    }
}

/// A person is about to start a conversation in a worktree of a project, and may send its first message any moment.
pub async fn expect(app: &'static App, project: &Project) -> Result<()> {
    let git = Git::at(&project.path);
    if listed::has_git(project).await
        && let Some(from) = remote(&git).await?
    {
        heard(app, &git, project, &from).await?;
    }
    Ok(())
}

/// A remote may answer after the conversation has begun. Its row says no more that it did not, if it has nothing else.
pub fn confirm(app: &'static App, project: Project, thread: ThreadId, start: &Start) {
    if start.fallback.is_none() {
        return;
    }
    let commit = start.commit.clone();
    host::task::spawn(async move {
        let git = Git::at(&project.path);
        let said = match remote(&git).await {
            Ok(Some(from)) => heard(app, &git, &project, &from).await,
            other => other,
        };
        let confirmed = said.and_then(|said| {
            if said.as_ref() != Some(&commit) {
                return Ok(());
            }
            app.write(|tx| {
                let is_there = |thread: &Thread| thread.worktree_start.as_ref().is_some_and(|it| it.commit == commit);
                if tx.find::<Thread>(thread)?.as_ref().is_some_and(is_there) {
                    let start = Some(Start { commit: commit.clone(), fallback: None, diverged: None });
                    tx.edit(thread, |thread: &mut Thread| thread.worktree_start = start)?;
                }
                Ok(())
            })
        });
        if let Err(error) = confirmed {
            log!("{thread}: what the remote of {} has stays unknown: {error:?}", project.path);
        }
    });
}

async fn heard(app: &'static App, git: &Git, project: &Project, from: &str) -> Result<Option<String>> {
    app.worktrees.heard.keep(key(&project.path), FRESH, ask(app, git, project, from)).await
}

/// Asks, and goes on when nobody waits any more: the next to come is glad of it.
async fn ask(app: &'static App, git: &Git, project: &Project, from: &str) -> Result<Option<String>> {
    let (git, from, key) = (git.clone(), from.to_string(), key(&project.path));
    let asked = async move { app.worktrees.asked.get(key, async { Ok(at_remote(&git, &from).await) }).await };
    host::task::spawn(asked).await?
}
