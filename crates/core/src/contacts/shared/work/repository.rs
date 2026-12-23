//! What two clones of one repository have in common: its name, and its commits.

use crate::{
    App,
    error::{Error, Result, refuse},
    git::Git,
    moves, protected,
};
use api::{ProjectId, projects::Project, shared::Outcome, threads::Thread};

pub fn check_commit(name: &str, field: &str) -> Result<()> {
    let is_one = matches!(name.len(), 40 | 64) && name.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    if is_one {
        return Ok(());
    }
    Err(Error::Invalid(format!("{field}: expected a full lowercase git commit object id")))
}

fn folder(app: &'static App, project: &str) -> Result<String> {
    let Ok(id) = project.parse::<ProjectId>() else { refuse!("compute.repository: expected a registered project") };
    app.read(|view| Ok(view.get::<Project>(id)?.path))
}

/// Where a project is on the network, however this machine goes there.
pub async fn name(app: &'static App, project: &str) -> Result<String> {
    match moves::repository(&Git::at(folder(app, project)?)).await? {
        Some(name) => Ok(name),
        None => refuse!("compute.repository: expected a registered git project with a normalized network remote"),
    }
}

/// Work starts from a commit that the project has here.
pub async fn check_base(app: &'static App, project: &str, base: &str) -> Result<()> {
    let git = Git::at(folder(app, project)?);
    let found = git.ask(["rev-parse", "--verify", &format!("{base}^{{commit}}")]).await?;
    let is_known = found.as_deref() == Some(base);
    if !is_known || git.ask(["merge-base", "--is-ancestor", base, "HEAD"]).await?.is_none() {
        refuse!("baseCommit: expected an existing exact commit of the registered project");
    }
    Ok(())
}

/// What a worker leaves, as git says and not the worker.
pub async fn outcome(app: &'static App, project: &str, worker: &Thread, base: &str, text: String) -> Result<Outcome> {
    let git = Git::at(&worker.cwd);
    let shared = ["rev-parse", "--path-format=absolute", "--git-common-dir"];
    let is_one = git.line(shared).await? == Git::at(folder(app, project)?).line(shared).await?;
    let branch = git.line(["symbolic-ref", "--short", "HEAD"]).await?;
    if !is_one || worker.branch.as_ref() != Some(&branch) {
        refuse!("compute.result: branch or repository identity changed");
    }
    let commit = git.line(["rev-parse", "--verify", "HEAD^{commit}"]).await?;
    if git.ask(["merge-base", "--is-ancestor", base, &commit]).await?.is_none() {
        refuse!("compute.result: captured worktree/base unavailable");
    }
    let mut look = protected::no_filters(&git.run(["config", "--null", "--name-only", "--list"]).await?);
    look.extend(["status", "--porcelain", "--untracked-files=normal"].map(String::from));
    let dirty = !git.run(look).await?.is_empty();
    let repository = name(app, project).await?;
    Ok(Outcome { repository, branch, base_commit: base.into(), commit, dirty, text })
}
