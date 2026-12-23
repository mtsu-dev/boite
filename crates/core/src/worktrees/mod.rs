//! Folders of their own for conversations: worktrees of a project, each on a branch.
//!
//! Nothing here loses work. What is committed nowhere stops a removal, or is kept as a commit when a person insists.

mod make;
mod recover;
mod repeated;

pub use make::{Made, New, add, head, name_branch, place, storage};
pub use recover::{present, ready, recover};
pub use repeated::repeated;

use crate::{
    App,
    error::{Error, Result, log, refuse},
    git::{Git, records},
    router::{Ctx, Routes},
    snapshot::Repository,
    store::Tx,
    team::Left,
    threads, turns,
};
use api::{
    Empty, ThreadId, Time,
    projects::{Project, ProjectParams},
    threads::Thread,
    worktrees::{
        Action, Cleanup, CleanupParams, Item, ItemKind, List, RecoverFolder, Recoveries, Recovery, Remove,
        RemoveParams, Removed, RemovedBecause, Report, Worktree, WorktreeRemoved,
    },
};
use futures_util::{StreamExt, TryStreamExt, stream};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::fs;

/// Writing every file of a large repository takes a while.
const CHECKOUT: Duration = Duration::from_secs(10 * 60);
/// How long an archived conversation keeps its folder: time to change one's mind.
pub const REGRET: Duration = Duration::from_secs(10 * 60);
/// What a forced removal kept.
const KEPT: &str = "refs/boite/kept/";

pub fn routes(routes: &mut Routes) {
    routes.call::<List, _>(|ctx, ProjectParams { project_id }| async move {
        look(ctx.app, &ctx.app.read(|view| view.get(project_id))?, |_| true).await
    });
    routes.call::<Remove, _>(remove);
    routes.call::<Recoveries, _>(recoveries);
    routes.call::<Cleanup, _>(cleanup);
    routes.call::<RecoverFolder, _>(recover);
}

/// The worktrees of a project that are `wanted`, and never the one it is itself.
async fn look(app: &'static App, project: &Project, wanted: impl Fn(&Worktree) -> bool) -> Result<Vec<Worktree>> {
    let git = Git::at(&project.path);
    let output = match git.run(["worktree", "list", "--porcelain", "-z"]).await {
        Err(Error::Because(..)) => return Ok(vec![]),
        output => output?,
    };
    let threads = app.read(|view| {
        // One that works there counts before one that is over.
        let sql = "SELECT data ->> 'cwd', id, data ->> 'title', archived FROM threads
                   ORDER BY archived, updated DESC";
        view.all(sql, [], |row| {
            Ok((PathBuf::from(row.get::<_, String>(0)?), row.get(1)?, row.get::<_, String>(2)?, row.get(3)?))
        })
    })?;
    let base = make::default_branch(&git, None).await?.map(|(_, commit)| commit);
    // The first is the main checkout. Four at once keep the disk busy and the machine free.
    let others = known(&output).into_iter().skip(1).filter(|(path, ..)| Path::new(path) != Path::new(&project.path));
    let others = others.map(|(path, head, branch)| {
        let here = threads.iter().find(|(cwd, ..)| cwd.starts_with(&path));
        let worktree = Worktree {
            path,
            branch,
            dirty: false,
            unmerged: false,
            applied: false,
            missing: false,
            thread_id: here.map(|(_, id, ..)| *id),
            thread_title: here.map(|(_, _, title, _)| title.clone()),
            thread_archived: here.is_some_and(|(.., archived)| *archived),
        };
        (worktree, head)
    });
    let looks = others.filter(|(worktree, _)| wanted(worktree)).map(|(mut worktree, head)| {
        let (git, base) = (&git, base.as_deref());
        async move { weigh(git, &mut worktree, &head, base).await.map(|()| worktree) }
    });
    stream::iter(looks.collect::<Vec<_>>()).buffered(4).try_collect().await
}

/// Where each worktree of a list of git's is, the commit in it, and its branch.
fn known(output: &[u8]) -> Vec<(String, String, Option<String>)> {
    let mut known: Vec<(String, String, Option<String>)> = vec![];
    for record in records(output) {
        let record = String::from_utf8_lossy(record);
        if let Some(path) = record.strip_prefix("worktree ") {
            // Git writes a path with slashes everywhere, and nobody else on Windows does.
            let path: PathBuf = Path::new(path).components().collect();
            known.push((path.to_string_lossy().into_owned(), String::new(), None));
        } else if let (Some(head), Some(last)) = (record.strip_prefix("HEAD "), known.last_mut()) {
            last.1 = head.into();
        } else if let (Some(branch), Some(last)) = (record.strip_prefix("branch refs/heads/"), known.last_mut()) {
            last.2 = Some(branch.into());
        }
    }
    known
}

/// Finds out what removing it would lose. `git` is in the project, which is there when the worktree is not.
async fn weigh(git: &Git, worktree: &mut Worktree, head: &str, base: Option<&str>) -> Result<()> {
    worktree.missing = !fs::try_exists(&worktree.path).await?;
    if !worktree.missing {
        worktree.dirty = Git::at(&worktree.path).is_dirty().await?;
    }
    let others = worktree.branch.iter().map(|branch| format!("--exclude={branch}"));
    let lonely = ["rev-list", "--max-count=1", head, "--not"].map(String::from).into_iter().chain(others);
    let lonely = lonely.chain(["--branches".into(), "--remotes".into()]);
    worktree.unmerged = !git.run(lonely).await?.is_empty();
    if let Some(base) = base.filter(|_| worktree.unmerged) {
        // Merging them again would change nothing.
        let merged = git.ask(["merge-tree", "--write-tree", base, head]).await?;
        worktree.applied = merged.is_some() && merged == git.ask(["rev-parse", &format!("{base}^{{tree}}")]).await?;
    }
    Ok(())
}

async fn remove(ctx: Ctx, RemoveParams { project_id, path, force }: RemoveParams) -> Result<Removed> {
    let project = ctx.app.read(|view| view.get::<Project>(project_id))?;
    let found = look(ctx.app, &project, |found| Path::new(&found.path) == Path::new(&path)).await?.pop();
    let Some(found) = found else { refuse!("{path} is not a worktree of {}.", project.name) };
    if let Some(title) = found.thread_title.as_ref().filter(|_| !found.thread_archived) {
        refuse!("The conversation {title} works in this worktree. Archive it first.");
    }
    if !force && found.dirty {
        refuse!("This worktree has changes that are not committed.");
    }
    let lonely = found.unmerged && !found.applied;
    if !force && lonely {
        refuse!("The branch of this worktree has commits that no other branch has.");
    }
    if !found.missing && (found.dirty || lonely) {
        keep(ctx.app, &found.path).await?;
    }
    let branch = !(found.missing && lonely);
    let git = Git::at(&project.path).within(CHECKOUT);
    let _alone = ctx.app.repositories.lock(PathBuf::from(&project.path)).await;
    git.run(["worktree", "remove", "--force", &found.path]).await?;
    Ok(Removed { ok: true, branch_deleted: branch && forget_branch(&git, &found).await? })
}

/// Commits everything in a worktree where only [`recoveries`] shows it.
async fn keep(app: &'static App, path: &str) -> Result<()> {
    let repository = Repository::open(Path::new(path)).await?;
    let _alone = app.repositories.lock(repository.store.clone()).await;
    let snapshot = repository.snapshot().await?;
    if let Some(large) = snapshot.large.keys().next() {
        refuse!("{large} is too large to be kept. Move it elsewhere first.");
    }
    let mut args = vec!["-c", "user.name=Boite", "-c", "user.email=boite@localhost", "commit-tree", &snapshot.tree];
    let head = Git::at(path).ask(["rev-parse", "--verify", "--quiet", "HEAD"]).await?;
    args.extend(head.iter().flat_map(|head| ["-p", head]));
    let commit = Git::at(path).line(args.into_iter().chain(["-m", path])).await?;
    let name = format!("{KEPT}{}-{}", Time::now().0, make::random());
    Git::at(path).run(["update-ref", &name, &commit]).await.map(drop)
}

/// Says whether there was one to delete.
async fn forget_branch(git: &Git, worktree: &Worktree) -> Result<bool> {
    let Some(branch) = &worktree.branch else { return Ok(false) };
    Ok(git.ask(["branch", "--delete", "--force", branch]).await?.is_some())
}

async fn recoveries(ctx: Ctx, _: Empty) -> Result<Vec<Recovery>> {
    let mut kept = vec![];
    for project in ctx.app.read(|view| view.rows::<Project>("", []))? {
        let refs = ["for-each-ref", "--format=%(refname)%00%(objectname)%00%(contents:subject)", KEPT];
        // A project outside git, or gone, has none.
        let Ok(Some(refs)) = Git::at(&project.path).ask(refs).await else { continue };
        kept.extend(refs.lines().filter_map(|line| {
            let mut fields = line.split('\0').map(String::from);
            let (recovery_path, commit, path) = (fields.next()?, fields.next(), fields.next()?);
            Some(Recovery { path, commit, recovery_path })
        }));
    }
    Ok(kept)
}

/// What becomes of a worktree on its own, and why.
fn judge(project: &Project, worktree: &Worktree) -> (Action, &'static str) {
    if worktree.thread_id.is_none() {
        (Action::Keep, "No conversation has it")
    } else if !worktree.thread_archived {
        (Action::Keep, "A conversation works in it")
    } else if project.auto_remove_worktrees == Some(false) {
        (Action::Keep, "This project keeps its worktrees")
    } else if worktree.dirty {
        (Action::Keep, "It has changes that are not committed")
    } else if worktree.unmerged && !worktree.applied && worktree.branch.is_none() {
        (Action::Keep, "It has commits that no branch has")
    } else if worktree.unmerged && !worktree.applied {
        (Action::Retire, "Its branch has commits that no other branch has")
    } else {
        (Action::Remove, "Everything in it is elsewhere")
    }
}

async fn cleanup(ctx: Ctx, CleanupParams { apply }: CleanupParams) -> Result<Report> {
    let mut items = vec![];
    for project in ctx.app.read(|view| view.rows::<Project>("", []))? {
        if !fs::try_exists(&project.path).await? {
            continue;
        }
        for worktree in look(ctx.app, &project, |_| true).await? {
            let (action, reason) = judge(&project, &worktree);
            let done = if apply && action != Action::Keep {
                Some(retire(ctx.app, &project, &worktree, action).await)
            } else {
                None
            };
            items.push(Item {
                kind: ItemKind::Worktree,
                project_id: Some(project.id),
                action,
                reason: reason.into(),
                done: done.as_ref().map(Result::is_ok),
                error: done.and_then(Result::err).map(|error| error.problem().message),
                path: worktree.path,
                branch: worktree.branch,
            });
        }
    }
    Ok(Report { applied: apply, items })
}

/// Does what was [judged](judge), and tells the conversation.
async fn retire(app: &'static App, project: &Project, worktree: &Worktree, action: Action) -> Result<()> {
    let git = Git::at(&project.path).within(CHECKOUT);
    let alone = app.repositories.lock(PathBuf::from(&project.path)).await;
    // Without force, git refuses if something was written since.
    git.run(["worktree", "remove", &worktree.path]).await?;
    let branch_deleted = action == Action::Remove && forget_branch(&git, worktree).await?;
    drop(alone);
    app.write(|tx| {
        let Some(thread) = worktree.thread_id else { return Ok(()) };
        let removed = WorktreeRemoved {
            path: worktree.path.clone(),
            branch: worktree.branch.clone(),
            branch_deleted,
            reason: RemovedBecause::Clean,
            pull_request: None,
            removed_at: tx.now,
        };
        // An agent that is kept ready there has lost its folder.
        turns::review(tx, thread);
        threads::edit(tx, thread, |thread| thread.worktree_removed = Some(removed)).map(drop)
    })
}

/// What a subagent that has ended leaves in its worktree. When that is nothing, the worktree goes.
pub async fn leave(app: &'static App, thread: &Thread) -> Result<Left> {
    let (Some(start), Some(project)) = (&thread.worktree_start, thread.project_id) else {
        return Ok(Left::default());
    };
    let git = Git::at(&thread.cwd);
    let dirty = git.has_own_files().await?;
    let commits = git.line(["rev-list", "--count", &format!("{}..HEAD", start.commit)]).await?;
    let commits = commits.parse().unwrap_or_default();
    let project = app.read(|view| view.get::<Project>(project))?;
    let again = app.read(|view| Ok(!turns::active(view, thread.id)?.is_empty()))?;
    if commits > 0 || dirty || again || project.auto_remove_worktrees == Some(false) {
        return Ok(Left { commits, dirty, error: None });
    }
    let worktree = Worktree {
        path: thread.cwd.clone(),
        branch: thread.branch.clone(),
        dirty,
        unmerged: false,
        applied: false,
        missing: false,
        thread_id: Some(thread.id),
        thread_title: None,
        thread_archived: false,
    };
    retire(app, &project, &worktree, Action::Remove).await?;
    Ok(Left::default())
}

/// An archived conversation has had its time: its worktree goes, if nothing would be lost.
pub fn tidy(tx: &mut Tx, thread: ThreadId) {
    tx.then(move |app| {
        tokio::spawn(async move {
            let tidied = async {
                let Some(thread) = app.read(|view| view.find::<Thread>(thread))? else { return Ok(()) };
                let Some(project) = thread.project_id.filter(|_| thread.archived) else { return Ok(()) };
                // One that was removed keeps its worktrees, for the day it is added again.
                let Some(project) = app.read(|view| view.find::<Project>(project))? else { return Ok(()) };
                let found = look(app, &project, |found| found.thread_id == Some(thread.id)).await?.pop();
                let Some(found) = found.filter(|found| !found.missing) else { return Ok(()) };
                match judge(&project, &found) {
                    (Action::Keep, _) => Ok(()),
                    (action, _) => retire(app, &project, &found, action).await,
                }
            };
            if let Err::<(), Error>(error) = tidied.await {
                log!("worktree of {thread}: {error:?}");
            }
        });
    });
}
