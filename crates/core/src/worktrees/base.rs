//! The commit a worktree starts from.

use super::make::PREFIX;
use crate::{
    error::{Result, refuse},
    git::Git,
};
use api::worktrees::Start;
use std::time::Duration;

/// Whoever may wait for a remote waits this long at most, whatever it does.
pub(super) const REMOTE: Duration = Duration::from_millis(2500);
/// How long it may take to answer. Nobody waits that long, and a look at a repository of this machine finds room beside.
const ASKED: Duration = Duration::from_secs(60);

pub(super) async fn commit(git: &Git, name: &str) -> Result<Option<String>> {
    git.ask(["rev-parse", "--verify", "--quiet", &format!("{name}^{{commit}}")]).await
}

/// The commit the default branch of a remote is at now, which is here from then on. `None` when it does not say.
pub(super) async fn at_remote(git: &Git, remote: &str) -> Option<String> {
    fetched(&git.clone().within(ASKED), remote).await.ok().flatten()
}

/// The commit a new worktree starts from as far as it is known here.
pub(super) async fn known(git: &Git, path: &str, remote: Option<&str>) -> Result<Start> {
    let Some(Known { name, commit, diverged }) = default_branch(git, remote).await? else {
        refuse!(
            { "says": "branch-default", "path": path },
            "cannot identify a default branch in {path}: a worktree starts from a commit, and there is none"
        );
    };
    Ok(Start { commit, fallback: remote.is_some().then_some(name), diverged: remote.is_some().then_some(diverged) })
}

/// The remote that counts: the one the person prefers, `origin`, or the first.
pub(super) async fn remote(git: &Git) -> Result<Option<String>> {
    let remotes = git.line(["remote"]).await?;
    let preferred = git.ask(["config", "--get", "checkout.defaultRemote"]).await?.unwrap_or_default();
    let named = |name: &str| remotes.lines().find(|remote| *remote == name);
    Ok(named(&preferred).or_else(|| named("origin")).or(remotes.lines().next()).map(String::from))
}

async fn fetched(git: &Git, remote: &str) -> Result<Option<String>> {
    let answer = git.line(["ls-remote", "--symref", remote, "HEAD"]).await?;
    let Some((branch, head)) = default_of(&answer) else { return Ok(None) };
    if commit(git, head).await?.is_none() {
        let quietly = ["fetch", "--quiet", "--no-write-fetch-head", "--no-tags", "--no-recurse-submodules"];
        git.run(quietly.into_iter().chain([remote, branch])).await?;
    }
    commit(git, head).await
}

/// The default branch a remote says it has, and its commit. What it says may be anything, and one that starts with a dash
/// would be an option of the next command.
fn default_of(answer: &str) -> Option<(&str, &str)> {
    let mut lines = answer.lines().filter_map(|line| line.strip_suffix("\tHEAD"));
    let branch = lines.clone().find_map(|line| line.strip_prefix("ref: "))?;
    let head = lines.find(|line| !line.starts_with("ref: "))?;
    let is_hash = matches!(head.len(), 40 | 64) && head.bytes().all(|byte| byte.is_ascii_hexdigit());
    (is_hash && branch.starts_with("refs/")).then_some((branch, head))
}

struct Known {
    name: String,
    commit: String,
    /// It and the one of the remote each have commits the other has not.
    diverged: bool,
}

/// The default branch as it is known here. Commits that were not pushed yet count.
async fn default_branch(git: &Git, remote: Option<&str>) -> Result<Option<Known>> {
    let mut names = vec![];
    if let Some(remote) = remote {
        let prefix = format!("refs/remotes/{remote}/");
        let followed = git.ask(["symbolic-ref", "--quiet", &format!("{prefix}HEAD")]).await?;
        names.extend(followed.as_deref().and_then(|name| name.strip_prefix(&prefix)).map(String::from));
    }
    names.extend(git.ask(["config", "--get", "init.defaultBranch"]).await?);
    names.extend(["main", "master"].map(String::from));
    let all = git.line(["for-each-ref", "--format=%(refname:strip=2)", "refs/heads/"]).await?;
    let own: Vec<_> = all.lines().filter(|name| !name.starts_with(PREFIX)).collect();
    names.extend((own.len() == 1).then(|| own[0].into()));
    for name in names {
        let local = commit(git, &format!("refs/heads/{name}")).await?;
        let tip = match remote {
            Some(remote) => commit(git, &format!("refs/remotes/{remote}/{name}")).await?,
            None => None,
        };
        let fork = match (&local, &tip) {
            (Some(local), Some(tip)) => git.ask(["merge-base", local, tip]).await?,
            _ => None,
        };
        let diverged = local.is_some() && tip.is_some() && fork != local && fork != tip;
        let is_behind = fork.is_some() && fork == local && local != tip;
        return Ok(Some(match (local, tip) {
            (None, None) => continue,
            (Some(commit), _) if !is_behind => Known { name, commit, diverged },
            (_, tip) => Known {
                name: format!("{}/{name}", remote.unwrap_or_default()),
                commit: tip.unwrap_or_default(),
                diverged,
            },
        }));
    }
    let here = commit(git, "HEAD").await?;
    Ok(here.map(|commit| Known { name: "HEAD".into(), commit, diverged: false }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remote_names_a_branch_and_no_option() {
        let hash = "0123abcd".repeat(5);
        let answer = |branch: &str, head: &str| format!("ref: {branch}\tHEAD\n{head}\tHEAD\n");
        assert_eq!(default_of(&answer("refs/heads/main", &hash)), Some(("refs/heads/main", &*hash)));
        assert_eq!(default_of(&answer("--upload-pack=touch", &hash)), None);
        // A name would be looked up among the branches that are here.
        assert_eq!(default_of(&answer("refs/heads/main", "main")), None);
        assert_eq!(default_of(&format!("{hash}\tHEAD\n")), None);
    }
}
