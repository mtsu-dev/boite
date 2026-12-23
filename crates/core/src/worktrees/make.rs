//! Worktrees that are made: where, on which branch, from which commit. And made again, when a conversation finds its
//! folder gone.

use crate::{
    App,
    error::{Error, Result, refuse},
    files,
    git::Git,
    moves, projects,
    router::Ctx,
    settings::settings,
    store::{Db, Tx},
    team::far,
    threads, token, turns, words,
};
use api::{
    Json, ThreadId, TurnId,
    projects::Project,
    settings::WorktreeStorage,
    threads::Thread,
    worktrees::{FolderAction, FolderGone, RecoverParams, Start},
};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{fs, runtime::Handle};

use super::CHECKOUT;

/// A conversation starts within this, whatever its remote does.
const REMOTE: Duration = Duration::from_millis(2500);
/// The longest branch name a person may choose.
const LONGEST: usize = 48;

/// What a new worktree is to be.
#[derive(Default)]
pub struct New {
    /// The name of its branch, or what to name one after.
    pub branch: Option<String>,
    pub title: Option<String>,
    /// The commit it starts from. What the project itself starts from, when nobody says.
    pub start: Option<Start>,
}

pub struct Made {
    pub path: String,
    pub branch: String,
    pub start: Start,
}

/// Makes a worktree of a project, on a new branch, for `change`. If that is refused, there never was one.
pub async fn add<T>(
    ctx: Ctx,
    project: &Project,
    new: New,
    change: impl FnOnce(&mut Tx, &Made) -> Result<T>,
) -> Result<T> {
    let made = make(ctx.app, project, new).await?;
    let changed = ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| change(tx, &made));
    if changed.is_err() {
        let git = Git::at(&project.path);
        let _ = git.run(["worktree", "remove", "--force", &made.path]).await;
        let _ = git.run(["branch", "-D", &made.branch]).await;
    }
    changed
}

async fn make(app: &'static App, project: &Project, New { branch, title, start }: New) -> Result<Made> {
    let git = Git::at(&project.path);
    if project.kind.is_some() || !git.is_repository().await? {
        refuse!("{} is not a git repository: a worktree needs one.", project.name);
    }
    let (branch, folder) = match branch.as_deref().map(str::trim) {
        Some(branch) => (chosen(&git, branch).await?, branch.to_string()),
        None => {
            let title = title.as_deref().map(|title| words::start(&slug(title), 40)).unwrap_or_default();
            let branch = format!("boite/{title}{}{}", if title.is_empty() { "" } else { "-" }, random());
            // The branch gets a better name later, and a folder keeps the one it has.
            (branch, format!("wt-{}{}", random(), random()))
        }
    };
    let start = match start {
        Some(start) => start,
        None => newest(&git).await?,
    };
    let path = place(app, project, &folder).await?.to_string_lossy().into_owned();
    let _alone = app.repositories.lock(PathBuf::from(&project.path)).await;
    git.within(CHECKOUT).run(["worktree", "add", "--no-track", "-b", &branch, &path, &start.commit]).await?;
    Ok(Made { path, branch, start })
}

/// Where the worktree of a branch goes.
pub async fn place(app: &'static App, project: &Project, branch: &str) -> Result<PathBuf> {
    let mut path = storage(app, project).await?.join(slug(branch));
    if fs::try_exists(&path).await? {
        path.set_file_name(format!("{}-{}", slug(branch), random()));
    }
    Ok(path)
}

/// A branch name a person chose, if git agrees and none has it.
async fn chosen(git: &Git, branch: &str) -> Result<String> {
    if branch.chars().count() > LONGEST || git.ask(["check-ref-format", "--branch", branch]).await?.is_none() {
        refuse!("{branch:?} cannot name a branch.");
    }
    if commit(git, &format!("refs/heads/{branch}")).await?.is_some() {
        refuse!("The branch {branch} exists already.");
    }
    Ok(branch.into())
}

/// Names the branch the core made up for a conversation, unless somebody else has a use for the name it has.
pub async fn name_branch(app: &'static App, thread: &Thread, old: &str, slug: &str) -> Result<()> {
    let Some(project) = thread.project_id else { return Ok(()) };
    let git = Git::at(&thread.cwd);
    let _alone = app.repositories.lock(app.read(|view| view.get::<Project>(project))?.path.into()).await;
    let here = git.ask(["symbolic-ref", "--quiet", "--short", "HEAD"]).await?;
    // Its name is known elsewhere once it was pushed.
    let (local, remote) = (format!("refs/heads/{old}"), format!("refs/remotes/*/{old}"));
    let shared = git
        .line([
            "for-each-ref",
            "--format=%(if:equals=refs/heads)%(refname:rstrip=-2)%(then)%(upstream)%(else)%(refname)%(end)",
            &local,
            &remote,
        ])
        .await?;
    if here.as_deref() != Some(old) || !shared.is_empty() {
        return Ok(());
    }
    let mut new = format!("boite/{slug}");
    if commit(&git, &format!("refs/heads/{new}")).await?.is_some() {
        new = format!("{new}-{}", random());
    }
    git.run(["branch", "-m", old, &new]).await?;
    app.write(|tx| {
        // Others can stand in the same folder.
        let holders = "WHERE data ->> 'cwd' = ?1 AND data ->> 'branch' = ?2";
        for holder in tx.rows::<Thread>(holders, (&thread.cwd, old))? {
            tx.edit(holder.id, |thread: &mut Thread| {
                (thread.branch, thread.branch_naming_pending) = (Some(new.clone()), false);
            })?;
        }
        Ok(())
    })
}

pub fn random() -> String {
    token::id::<4>("")
}

/// Letters every branch and folder can have.
fn slug(text: &str) -> String {
    let words = text.split(|letter: char| !letter.is_ascii_alphanumeric()).filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join("-").to_lowercase()
}

/// The folder that has the worktrees of a project, as the settings say.
async fn storage(app: &'static App, project: &Project) -> Result<PathBuf> {
    if let WorktreeStorage::Shared { directory } = app.read(|view| settings(view))?.worktree_storage {
        let name = Path::new(&project.path).file_name().unwrap_or_default().to_string_lossy();
        let folder = Path::new(&directory.0).join(format!("{}-{}", slug(&name), project.id));
        fs::create_dir_all(&folder).await?;
        return Ok(folder);
    }
    let own = Path::new(&project.path).join(".boite");
    let folder = own.join("worktrees");
    fs::create_dir_all(&folder).await?;
    // Nothing under it shows in the status of the project.
    if !fs::try_exists(own.join(".gitignore")).await? {
        fs::write(own.join(".gitignore"), "*\n").await?;
    }
    Ok(folder)
}

/// The commit a folder of a project is at. Not asked while a branch takes another name: for a moment it has none.
pub async fn head(app: &'static App, project: &Project, folder: &str) -> Result<Option<String>> {
    let _alone = app.repositories.lock(PathBuf::from(&project.path)).await;
    commit(&Git::at(folder), "HEAD").await
}

async fn commit(git: &Git, name: &str) -> Result<Option<String>> {
    git.ask(["rev-parse", "--verify", "--quiet", &format!("{name}^{{commit}}")]).await
}

/// The commit a new worktree starts from: what the default branch of the remote is now, or what is known of it here.
async fn newest(git: &Git) -> Result<Start> {
    let remotes = git.line(["remote"]).await?;
    let mut remotes = remotes.lines();
    let first = remotes.next();
    let remote = if remotes.clone().any(|remote| remote == "origin") { Some("origin") } else { first };
    if let Some(remote) = remote
        && let Ok(Some(commit)) = fetched(&git.clone().within(REMOTE), remote).await
    {
        return Ok(Start { commit, fallback: None });
    }
    let Some((name, commit)) = default_branch(git, remote).await? else {
        refuse!("This repository has no commit yet: a worktree starts from one.");
    };
    Ok(Start { commit, fallback: remote.map(|_| name) })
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
    branch.starts_with("refs/").then_some((branch, head))
}

/// The default branch as it is known here, and its commit. Commits that were not pushed yet count.
pub async fn default_branch(git: &Git, remote: Option<&str>) -> Result<Option<(String, String)>> {
    let mut names = vec![];
    if let Some(remote) = remote {
        let tracked = git.ask(["symbolic-ref", "--quiet", "--short", &format!("refs/remotes/{remote}/HEAD")]).await?;
        if let Some(tracked) = tracked {
            let local = tracked[remote.len() + 1..].to_owned();
            let ahead = git.ask(["merge-base", "--is-ancestor", &tracked, &format!("refs/heads/{local}")]).await?;
            names.extend(if ahead.is_some() { [local, tracked] } else { [tracked, local] });
        }
    }
    names.extend(git.ask(["config", "init.defaultBranch"]).await?);
    names.extend(["main", "master", "HEAD"].map(String::from));
    for name in names {
        if let Some(commit) = commit(git, &name).await? {
            return Ok(Some((name, commit)));
        }
    }
    Ok(None)
}

/// The conversation a turn begins in, with its folder there: a worktree that went comes back from its branch.
pub async fn ready(app: &'static App, thread: ThreadId, turn: Option<TurnId>) -> Result<Thread> {
    let thread = app.read(|view| view.get::<Thread>(thread))?;
    let there = fs::metadata(&thread.cwd).await.is_ok_and(|found| found.is_dir());
    if there && thread.folder_gone.is_none() && thread.worktree_removed.is_none() {
        return Ok(thread);
    }
    let project = app.read(|view| thread.project_id.map(|project| view.get::<Project>(project)).transpose())?;
    let back = if there { Some(None) } else { back(app, project.as_ref(), &thread).await? };
    let Some(start) = back else { return Err(lost(app, project.as_ref(), &thread, turn).await?) };
    app.write(|tx| {
        tx.edit(thread.id, |thread: &mut Thread| {
            if let Some(commit) = start {
                thread.worktree_start = Some(Start { commit, fallback: None });
            }
            thread.folder_gone = None;
            thread.worktree_removed = None;
        })
    })
}

/// Refuses a prompt before there is a turn, when the folder it is for is gone for good. A worktree that may come back
/// does so in the turn.
pub fn check_folder(app: &'static App, thread: ThreadId) -> Result<()> {
    let thread = app.read(|view| view.get::<Thread>(thread))?;
    if thread.archived || Path::new(&thread.cwd).is_dir() {
        return Ok(());
    }
    let project = app.read(|view| thread.project_id.map(|project| view.get::<Project>(project)).transpose())?;
    Handle::current().block_on(async {
        match may_come_back(app, project.as_ref(), &thread).await? {
            true => Ok(()),
            false => Err(lost(app, project.as_ref(), &thread, None).await?),
        }
    })
}

async fn may_come_back(app: &'static App, project: Option<&Project>, thread: &Thread) -> Result<bool> {
    let (Some(project), Some(branch)) = (project, &thread.branch) else { return Ok(false) };
    Ok(has_branch(&Git::at(&project.path), branch).await
        || thread.worktree_removed.as_ref().is_some_and(|removed| removed.branch_deleted)
        || app.read(|view| base(view, project, thread))?.is_some())
}

async fn has_branch(git: &Git, branch: &str) -> bool {
    matches!(commit(git, &format!("refs/heads/{branch}")).await, Ok(Some(_)))
}

/// Has a conversation wait until a person says where it goes on. The error says so to whoever wanted its folder now.
async fn lost(app: &'static App, project: Option<&Project>, thread: &Thread, turn: Option<TurnId>) -> Result<Error> {
    let worktree = match project {
        Some(project) => Git::at(&project.path).is_repository().await.unwrap_or_default(),
        None => false,
    };
    let (path, branch) = (thread.cwd.clone(), thread.branch.clone());
    app.write(|tx| {
        let now = tx.now;
        threads::edit(tx, thread.id, |thread| {
            let before = thread.folder_gone.take().filter(|gone| gone.path == path);
            let at = before.as_ref().map_or(now, |gone| gone.at);
            let turn_id = turn.or(before.and_then(|gone| gone.turn_id));
            thread.folder_gone = Some(FolderGone { path, at, turn_id, branch, worktree });
        })
    })?;
    Ok(files::gone(thread.id, Path::new(&thread.cwd)))
}

/// Where a new branch of a subagent starts, at its first turn or after one that left nothing: with what its parent has
/// now, or what the project has here if that works on another machine.
fn base(db: &Db, project: &Project, thread: &Thread) -> Result<Option<String>> {
    Ok(match thread.parent_thread_id {
        Some(parent) => Some(db.get::<Thread>(parent)?.cwd),
        None => far::guest(db, thread.id)?.map(|_| project.path.clone()),
    })
}

/// Checks the branch of a conversation out where its worktree was, or is to be. Gives the commit it starts from when the
/// branch is new, and `None` when it cannot.
async fn back(app: &'static App, project: Option<&Project>, thread: &Thread) -> Result<Option<Option<String>>> {
    let (Some(project), Some(branch)) = (project, &thread.branch) else { return Ok(None) };
    let git = Git::at(&project.path).within(CHECKOUT);
    let exists = has_branch(&git, branch).await;
    let mut args = vec!["worktree", "add", "--force"];
    let mut start = None;
    if exists {
        args.extend([&*thread.cwd, branch]);
    } else if let Some(from) = app.read(|view| base(view, project, thread))? {
        let Some(head) = head(app, project, &from).await? else { return Ok(None) };
        let head = start.insert(head);
        args.extend(["--no-track", "-b", branch, &thread.cwd, head]);
    } else if thread.worktree_removed.as_ref().is_some_and(|removed| removed.branch_deleted) {
        // All it had is in the default branch by now.
        let head = start.insert(newest(&git).await?.commit);
        args.extend(["--no-track", "-b", branch, &thread.cwd, head]);
    } else {
        return Ok(None);
    }
    let _alone = app.repositories.lock(PathBuf::from(&project.path)).await;
    let made = git.ask(args).await?.is_some();
    Ok(made.then_some(start))
}

/// A person says where a conversation whose folder is gone works from now on.
pub async fn recover(ctx: Ctx, asked: RecoverParams) -> Result<Json<Thread>> {
    let RecoverParams { thread_id, action, project_id } = asked;
    if action == FolderAction::Check {
        ready(ctx.app, thread_id, None).await?;
        return ctx.app.write(|tx| threads::edit(tx, thread_id, |_| {}));
    }
    let (thread, project) = ctx.app.read(|view| {
        let thread = view.get::<Thread>(thread_id)?;
        let project = project_id.or(thread.project_id).ok_or_else(|| Error::missing("project of", thread_id))?;
        Ok((thread, view.get::<Project>(project)?))
    })?;
    if thread.folder_gone.is_none() {
        refuse!("The folder of this conversation is not gone.");
    }
    moves::refuse_locked(&thread)?;
    let settle = |tx: &mut Tx, cwd: String, own: Option<&Made>| {
        threads::edit(tx, thread_id, |thread| {
            thread.project_id = Some(project.id);
            thread.cwd = cwd;
            thread.branch = own.map(|made| made.branch.clone());
            thread.worktree_start = own.map(|made| made.start.clone());
            (thread.folder_gone, thread.worktree_removed) = (None, None);
            // An agent finds its session by the folder it ran in.
            turns::forget_session(thread);
        })
    };
    if action == FolderAction::Worktree {
        let new = New { title: Some(thread.title), ..New::default() };
        return add(ctx, &project, new, |tx, made| settle(tx, made.path.clone(), Some(made))).await;
    }
    let cwd = projects::folder_of(&project)?;
    ctx.app.write(|tx| settle(tx, cwd, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remote_names_a_branch_and_no_option() {
        let answer = |branch: &str| format!("ref: {branch}\tHEAD\n0123abcd\tHEAD\n");
        assert_eq!(default_of(&answer("refs/heads/main")), Some(("refs/heads/main", "0123abcd")));
        assert_eq!(default_of(&answer("--upload-pack=touch")), None);
        assert_eq!(default_of("0123abcd\tHEAD\n"), None);
    }
}
