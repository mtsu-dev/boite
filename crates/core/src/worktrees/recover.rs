//! A conversation whose folder is gone. It says so in its row and does nothing more, until a person says where it works
//! from now on.

use super::{
    CHECKOUT,
    base::{commit, remote},
    gate, key,
    listed::has_git,
    make::{self, Made, New, add, back, hide, root},
    undo,
};
use crate::{
    App,
    error::{Error, Result, log, refuse},
    files,
    git::Git,
    moves, projects,
    router::Ctx,
    store::{Db, Tx},
    threads, turns,
};
use api::{
    Json, ProjectId, ThreadId, TurnId,
    projects::Project,
    threads::Thread,
    turns::ResumeParams,
    worktrees::{FolderAction, FolderGone, RecoverParams, Start},
};
use serde_json::json;
use std::{path::Path, time::Duration};
use tokio::{fs, runtime::Handle};

/// A person waits for that branch: without it the conversation begins again from another commit.
const FETCH: Duration = Duration::from_secs(60);

async fn is_there(folder: &str) -> bool {
    fs::metadata(folder).await.is_ok_and(|found| found.is_dir())
}

/// The conversation a turn begins in, with its folder there: a worktree that went comes back from its branch.
pub async fn ready(app: &'static App, thread: ThreadId, turn: Option<TurnId>) -> Result<Thread> {
    let thread = app.read(|view| view.get::<Thread>(thread))?;
    let project = app.read(|view| thread.project_id.map(|project| view.get::<Project>(project)).transpose())?;
    if let Some(project) = project.as_ref().filter(|_| thread.branch.is_some()) {
        if app.worktrees.leaving.lock().contains(&key(&thread.cwd)) {
            // It comes back for this turn, or is gone when the removal ends.
            drop(gate(app, &project.path).await);
        }
        let root = app.read(|view| root(view, project))?;
        if Path::new(&thread.cwd).starts_with(&root) && is_there(&thread.cwd).await {
            // Somebody may have cleaned the folder of the project.
            hide(project, &root).await?;
        }
    }
    let there = is_there(&thread.cwd).await && !undo::is_part(thread.cwd.as_ref());
    if there && thread.folder_gone.is_none() && thread.worktree_removed.is_none() {
        return Ok(thread);
    }
    let back = if there { Ok(Some(None)) } else { back(app, project.as_ref(), &thread).await };
    // Only a person can free its branch, or say where else it goes on.
    let (back, refused) = match back {
        Err(error) if make::is_elsewhere(&error) => (None, Some(error)),
        back => (back?, None),
    };
    let Some(start) = back else {
        // Git ended with this core, and the folder comes back with the next one.
        if app.ending.borrow().is_some() {
            refuse!("the core is stopping; reconnect before sending another prompt");
        }
        let worktree = match &project {
            Some(project) => has_git(project).await,
            None => false,
        };
        let (path, branch) = (thread.cwd.clone(), thread.branch.clone());
        app.write(|tx| {
            let at = tx.now;
            threads::edit(tx, thread.id, |thread| {
                // The turn that failed for it goes on once the folder is back.
                let turn_id = turn.or(thread.folder_gone.take().and_then(|gone| gone.turn_id));
                thread.folder_gone = Some(FolderGone { path, at, turn_id, branch, worktree });
            })
        })?;
        return Err(refused.unwrap_or_else(|| files::gone(thread.id, thread.cwd.as_ref())));
    };
    app.write(|tx| tx.edit(thread.id, |thread: &mut Thread| is_back(thread, start)))
}

/// Its worktree is there again, from a commit that is not the one it started from if it says so.
fn is_back(thread: &mut Thread, start: Option<String>) {
    if let Some(commit) = start {
        thread.worktree_start = Some(Start { commit, fallback: None, diverged: None });
    }
    (thread.folder_gone, thread.worktree_removed) = (None, None);
}

/// Refuses a prompt for a conversation without a folder, before there is a turn. It holds the one who sends it only
/// when the folder is not there.
pub fn present(app: &'static App, id: ThreadId) -> Result<()> {
    let thread = app.read(|view| view.find::<Thread>(id))?;
    let works_here = |thread: &Thread| !thread.archived && !moves::is_locked(thread);
    match thread.filter(|thread| works_here(thread) && !Path::new(&thread.cwd).is_dir()) {
        Some(_) => Handle::current().block_on(ready(app, id, None)).map(drop),
        None => Ok(()),
    }
}

/// A person says where a conversation whose folder is gone works from now on.
pub async fn recover(ctx: Ctx, asked: RecoverParams) -> Result<Json<Thread>> {
    let RecoverParams { thread_id, action, project_id } = asked;
    if action == FolderAction::Unknown {
        return Err(unfit(
            thread_id,
            "action",
            "check, folder, worktree",
            "action: Boite knows check, folder and worktree.",
        ));
    }
    let thread = ctx.app.read(|view| movable(view, thread_id))?;
    if action == FolderAction::Check {
        return look_again(ctx.app, &thread).await;
    }
    if is_there(&thread.cwd).await {
        let expected = "a conversation whose folder is gone";
        refuse!(
            { "says": "folder-there", "folder": thread.cwd, "threadId": thread_id, "field": "threadId", "expected": expected },
            "The folder {} is there: there is nothing to recover.", thread.cwd
        );
    }
    let own = thread.project_id.filter(|_| thread.agent_session_id.is_none());
    let Some(own) = own else {
        refuse!(
            { "says": "folder-mochi", "threadId": thread_id, "field": "threadId", "expected": "a conversation of a project" },
            "A mochi keeps its folder: put it back, then check again."
        );
    };
    let place = if action == FolderAction::Folder {
        in_folder(ctx, &thread, project_id).await?
    } else {
        in_worktree(ctx, &thread, own).await?
    };
    match place {
        Place::Settled(row) => Ok(row),
        Place::At(project, cwd) => ctx.app.write(|tx| settle(tx, &thread, &project, &cwd, None)),
    }
}

enum Place {
    /// It has been written with the worktree it needed.
    Settled(Json<Thread>),
    At(Project, String),
}

fn unfit(thread: ThreadId, field: &str, expected: &str, message: impl Into<String>) -> Error {
    Error::Because(message.into(), json!({ "threadId": thread, "field": field, "expected": expected }))
}

fn movable(db: &Db, id: ThreadId) -> Result<Thread> {
    let thread = db.get::<Thread>(id)?;
    moves::refuse_locked(&thread)?;
    let wrong = |expected: &str, message: &str| Err(unfit(id, "threadId", expected, message));
    if thread.archived {
        return wrong(
            "a conversation that is not archived",
            "An archived conversation runs nothing. Bring it back first.",
        );
    }
    if thread.parent_thread_id.is_some() {
        return wrong(
            "a conversation that no other started",
            "It works where its parent does. Recover that one instead.",
        );
    }
    if threads::is_busy(db, id)? {
        return wrong("an idle conversation", "It has a turn that runs or waits. Stop it first.");
    }
    Ok(thread)
}

/// The turn that failed goes on, if it is still the last.
async fn look_again(app: &'static App, thread: &Thread) -> Result<Json<Thread>> {
    let failed = thread.folder_gone.as_ref().and_then(|gone| gone.turn_id);
    let there = match ready(app, thread.id, None).await {
        Ok(_) => true,
        Err(Error::Because(_, data)) if data["reason"] == "cwd-gone" => false,
        Err(error) => return Err(error),
    };
    let recovery = app.read(|view| view.get::<Thread>(thread.id))?.recovery;
    if let Some(turn_id) = failed.filter(|turn| there && recovery.is_some_and(|it| it.turn_id == *turn)) {
        let thread_id = thread.id;
        let again = ResumeParams { thread_id, turn_id, model: None, effort: None, expected_selection_version: None };
        if let Err(error) = app.write(|tx| turns::resume_failed(tx, again)) {
            // The folder is back all the same, and the person can still resume it.
            let why = error.problem().message;
            log!("{thread_id}: its folder is back, but the turn that failed for it did not go on: {why}");
        }
    }
    app.write(|tx| threads::edit(tx, thread.id, |_| {}))
}

async fn in_folder(ctx: Ctx, thread: &Thread, project: Option<ProjectId>) -> Result<Place> {
    let Some(project) = project else {
        let message = "Name the project to work in.";
        return Err(unfit(thread.id, "projectId", "a project whose folder exists", message));
    };
    let project = with_folder(ctx.app, thread, project).await?;
    let cwd = projects::folder_of(&project, &thread.title)?;
    Ok(Place::At(project, cwd))
}

/// Its branch again, from here or from the remote, or a new one from what the project starts from now.
async fn in_worktree(ctx: Ctx, thread: &Thread, project: ProjectId) -> Result<Place> {
    let project = with_folder(ctx.app, thread, project).await?;
    if !has_git(&project).await {
        let expected = "a project in a git repository";
        refuse!(
            { "says": "worktree-git", "folder": project.path, "threadId": thread.id, "field": "projectId", "expected": expected },
            "{} is not a git repository: a worktree needs one. Choose another folder.", project.path
        );
    }
    let mut start = back(ctx.app, Some(&project), thread).await?;
    if let (None, Some(branch)) = (&start, &thread.branch) {
        start = pull(ctx.app, &project, branch, &thread.cwd).await?.map(Some);
    }
    if let Some(start) = start {
        let row = ctx.app.write(|tx| {
            still(tx, thread)?;
            threads::edit(tx, thread.id, |thread| {
                is_back(thread, start);
                forget_why(thread);
            })
        })?;
        return Ok(Place::Settled(row));
    }
    let settled = add(ctx, &project, New::default(), |tx, made| settle(tx, thread, &project, &made.path, Some(made)));
    settled.await.map(Place::Settled)
}

/// Checks a branch out that only the remote has, and gives the commit it is at there.
async fn pull(app: &'static App, project: &Project, branch: &str, path: &str) -> Result<Option<String>> {
    let git = Git::at(&project.path);
    let Some(remote) = remote(&git).await? else { return Ok(None) };
    let tracked = format!("refs/remotes/{remote}/{branch}");
    let wanted = format!("+refs/heads/{branch}:{tracked}");
    let quietly = ["fetch", "--quiet", "--no-tags", "--no-recurse-submodules"];
    let fetched = git.clone().within(FETCH).ask(quietly.into_iter().chain([&*remote, &*wanted])).await;
    if !matches!(fetched, Ok(Some(_))) || commit(&git, &tracked).await?.is_none() {
        return Ok(None);
    }
    let start = format!("{remote}/{branch}");
    let args = ["worktree", "add", "--force", "--track", "-b", branch, path, &start];
    let _alone = gate(app, &project.path).await;
    if git.of_person().within(CHECKOUT).ask(args).await?.is_none() {
        return Ok(None);
    }
    // Another fetch may have moved the branch while this one waited for its turn.
    commit(&Git::at(path), "HEAD").await
}

async fn with_folder(app: &'static App, thread: &Thread, project: ProjectId) -> Result<Project> {
    let project = app.read(|view| view.get::<Project>(project))?;
    if is_there(&project.path).await {
        return Ok(project);
    }
    let Project { name, path, .. } = project;
    refuse!(
        {
            "says": "project-folder",
            "name": name,
            "folder": path,
            "threadId": thread.id,
            "field": "projectId",
            "expected": "a project whose folder exists"
        },
        "The folder {path} of project {name} does not exist."
    )
}

/// Git and the disk took their time, and the conversation may have gone on meanwhile.
fn still(tx: &Tx, before: &Thread) -> Result<Thread> {
    let now = movable(tx, before.id)?;
    if (now.project_id, &now.cwd) != (before.project_id, &before.cwd) {
        refuse!({ "says": "thread-moved", "folder": now.cwd }, "This conversation moved to {} meanwhile.", now.cwd);
    }
    Ok(now)
}

fn settle(tx: &mut Tx, thread: &Thread, project: &Project, cwd: &str, own: Option<&Made>) -> Result<Json<Thread>> {
    let thread = still(tx, thread)?;
    moves::relocate(tx, &thread, project, cwd, own)?;
    threads::edit(tx, thread.id, forget_why)
}

/// The turn that failed can still go on. The folder no longer explains why it did not.
fn forget_why(thread: &mut Thread) {
    if let Some(recovery) = &mut thread.recovery {
        recovery.detail = None;
    }
}
