//! What pull requests say of a branch: that somebody still waits for one, or that one was merged with all it had.

use super::{
    Pulls,
    address::{Address, Repository},
    best, github, page, remote,
};
use crate::{
    App,
    error::Result,
    store::{Db, Document},
};
use api::{
    ThreadId,
    projects::Project,
    pulls::{LinkedPullRequest, PullState},
    threads::Thread,
    worktrees::MergedIn,
};

/// The branch an open pull request comes from.
pub struct Head {
    /// `host/owner/name`, in small letters.
    pub repository: String,
    pub branch: String,
}

/// Those of the pull requests that conversations at work linked, as they were read last. One from a fork that is gone
/// counts as one of the repository itself: that keeps a branch, and never loses one.
pub fn open_heads(db: &Db) -> Result<Vec<Head>> {
    let mut heads = vec![];
    for thread in Pulls::ids(db)? {
        if !db.find::<Thread>(thread)?.is_some_and(|thread| !thread.archived) {
            continue;
        }
        let links = Pulls::of(db, thread)?.links.into_iter();
        for link in links.filter(|link| link.state == PullState::Open && !link.head.is_empty()) {
            let Some(Address { repository, .. }) = Address::of(&link.url) else { continue };
            let from = if link.head_repository.is_empty() { &repository.path } else { &link.head_repository };
            heads.push(Head { repository: named(&repository.host, from), branch: link.head });
        }
    }
    Ok(heads)
}

fn named(host: &str, path: &str) -> String {
    format!("{host}/{path}").to_lowercase()
}

/// Where a remote is, in the words of [`Head`].
pub fn repository_of(url: &str) -> Option<String> {
    Repository::of_remote(url).map(|found| named(&found.host, &found.path))
}

/// The pull request that was merged with exactly `commit`, unless another of its branch is open. One that the
/// conversation linked counts under any name, or none: its agent may have pushed the commit as another branch. What
/// GitHub does not say proves nothing.
pub async fn merged(
    app: &'static App,
    thread: Option<ThreadId>,
    project: &Project,
    branch: Option<&str>,
    commit: &str,
) -> Option<MergedIn> {
    let repository = app.pulls.remotes.keep(project.id, super::REMOTE, remote(app, project.id)).await.ok()??;
    let links = match thread {
        Some(thread) => app.read(|view| Pulls::of(view, thread)).ok()?.links,
        None => vec![],
    };
    let mut proof = None;
    for address in links.iter().rev().filter_map(|link| Address::of(&link.url)) {
        if !address.repository.path.eq_ignore_ascii_case(&repository.path) {
            continue;
        }
        let pull = github::one(&address).await.ok()?;
        match pull.link.state {
            PullState::Open => return None,
            PullState::Merged if pull.tip == commit => proof = proof.or(Some(pull.link)),
            _ => {}
        }
    }
    let is = |link: LinkedPullRequest| MergedIn { number: link.number, url: link.url };
    let Some(branch) = branch else { return proof.map(is) };
    let page = page(app, &repository).await.ok()?;
    let of_branch = if page.whole { page.pulls } else { github::of_branch(&repository, branch).await.ok()? };
    if best(of_branch.iter().cloned(), branch).is_some_and(|link| link.state == PullState::Open) {
        return None;
    }
    let own = |pull: &&github::Pull| !pull.foreign && pull.link.head == branch && pull.tip == commit;
    let is_merged = |link: &&LinkedPullRequest| link.state == PullState::Merged;
    let named = || of_branch.iter().filter(own).map(|pull| &pull.link).find(is_merged).cloned();
    proof.or_else(named).map(is)
}
