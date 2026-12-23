//! Why a worktree has to wait before it goes on its own: somebody works in it, did so a moment ago, or may come back.

use super::{
    listed::{self, Holder, Listed},
    make,
    removal::touched,
};
use crate::{App, pulls::Head};
use api::{ThreadId, Time, projects::Project};
use std::{collections::HashSet, time::Duration};
use tokio::sync::OnceCell;

/// How long everybody in it must have been away: time to change one's mind.
const GRACE: Duration = Duration::from_secs(60 * 60);
const DAY: i64 = 24 * 60 * 60 * 1000;

/// Why it stays, where that is an answer and no failure.
pub(super) type Unless<T> = Result<T, String>;

/// The conversations at rest that give it up, none when all in it are away, or why it has to wait.
pub(super) async fn waits(
    app: &'static App,
    one: &Listed,
    here: &[&Holder],
    heads: &[Head],
    claims: &Claims<'_>,
    days: i64,
) -> Unless<Vec<ThreadId>> {
    if let Some(branch) = &one.branch
        && claims.has(heads, branch).await
    {
        return Err(linked(branch));
    }
    let now = Time::now();
    if here.is_empty() {
        return match (&one.branch, touched(&one.path)) {
            (Some(branch), _) if !branch.starts_with(make::PREFIX) => {
                Err(format!("no thread, and {branch} is not a {} branch", make::PREFIX))
            }
            (_, None) => Err("its .git file cannot be read".into()),
            (_, Some(at)) if at + GRACE > now => Err("git touched it less than an hour ago".into()),
            _ => Ok(vec![]),
        };
    }
    let runs = |holder: &&&Holder| super::is_at_work(app, holder.id);
    let open: Vec<_> = here.iter().filter(|holder| holder.settled.is_none()).collect();
    if open.is_empty() {
        let running: Vec<_> = here.iter().filter(runs).collect();
        if !running.is_empty() {
            return Err(format!("{} put-away thread{} still using it ({})", running.len(), s(&running), ids(&running)));
        }
        // The parent of a subagent has its answer, and never looks into its folder.
        let is_due = |holder: &&Holder| {
            holder.is_child && !holder.is_deleted || holder.settled.is_some_and(|at| at + GRACE <= now)
        };
        let why = "a thread in it was put away less than an hour ago";
        return if here.iter().all(is_due) { Ok(vec![]) } else { Err(why.into()) };
    }
    let busy = format!("{} thread{} not archived, done or deleted ({})", open.len(), s(&open), ids(&open));
    if days == 0 || one.branch.is_none() {
        return Err(busy);
    }
    if open.iter().any(|holder| holder.is_busy) {
        return Err(format!("{busy}, at work"));
    }
    let last = here.iter().map(|holder| holder.updated).chain([touched(&one.path).unwrap_or(now)]).max();
    let idle = (now.0 - last.unwrap_or(now).0) / DAY;
    if idle < days {
        return Err(format!("{busy}, idle for {idle} of {days} days"));
    }
    let running: Vec<_> = here.iter().filter(runs).collect();
    if !running.is_empty() {
        let (count, s, ids) = (running.len(), s(&running), ids(&running));
        return Err(format!("{count} idle thread{s} still running a process there ({ids})"));
    }
    Ok(open.iter().map(|holder| holder.id).collect())
}

/// The branches that open pull requests of conversations at work come from. An agent often waits for the checks of one
/// from another folder.
pub(super) struct Claims<'a> {
    project: &'a Project,
    remotes: OnceCell<Option<HashSet<String>>>,
}

impl<'a> Claims<'a> {
    pub fn of(project: &'a Project) -> Self {
        Self { project, remotes: OnceCell::new() }
    }

    pub async fn remotes(&self) -> Option<&HashSet<String>> {
        self.remotes.get_or_init(|| listed::fetched(self.project)).await.as_ref()
    }

    /// The remotes are only read for a name that some pull request has.
    async fn has(&self, heads: &[Head], branch: &str) -> bool {
        heads.iter().any(|head| head.branch == branch) && is_claimed(heads, branch, self.remotes().await)
    }
}

/// Where git names no repository, every head of that name counts.
pub(super) fn is_claimed(heads: &[Head], branch: &str, remotes: Option<&HashSet<String>>) -> bool {
    let is_here = |head: &Head| remotes.is_none_or(|remotes| remotes.contains(&head.repository));
    heads.iter().any(|head| head.branch == branch && is_here(head))
}

pub(super) fn linked(branch: &str) -> String {
    format!("a live thread links an open pull request on {branch}")
}

fn s<T>(all: &[T]) -> &'static str {
    if all.len() == 1 { "" } else { "s" }
}

fn ids(all: &[&&Holder]) -> String {
    all.iter().map(|holder| holder.id.to_string()).collect::<Vec<_>>().join(", ")
}
