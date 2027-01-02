//! Folders of their own for conversations: worktrees of a project, each on a branch.
//!
//! Nothing here loses work. What is committed nowhere stops a removal, or is kept as a commit when a person insists.

mod base;
mod cleanup;
mod emptied;
mod listed;
mod make;
mod recover;
mod remote;
mod removal;
mod repeated;
mod scratch;
mod seed;
mod undo;
mod waits;

pub use cleanup::{due, hasten};
pub use make::{Made, New, add, carry_out, head, name_branch, place, plan, root};
pub use recover::{present, ready, recover};
pub use remote::{Hurry, confirm, expect};
pub use repeated::repeated;
pub use scratch::due as scratch_due;
pub use undo::{is_part, undo};

use crate::{
    App, checkpoints,
    error::{Error, Result, log, refuse},
    files,
    git::Git,
    router::{Ctx, Routes},
    settings::settings,
    shared::Shared,
    snapshot::{LARGE, Repository},
    store::Tx,
    team::Left,
    turns,
};
use api::{
    Empty, ThreadId, Time,
    projects::{Project, ProjectParams},
    settings::KeepWhen,
    threads::Thread,
    worktrees::{
        Cleanup, CleanupParams, List, RecoverFolder, Recoveries, Recovery, Remove, RemoveParams, Removed, Report,
    },
};
use emptied::Leftovers;
use host::task::spawn_blocking;
use listed::{Listed, key};
use parking_lot::Mutex;
use removal::{Branch, Settled};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::sync::OwnedMutexGuard;

/// Writing every file of a large repository takes a while.
const CHECKOUT: Duration = Duration::from_secs(10 * 60);
/// What a removal kept of commits and changes that nothing else has.
const KEPT: &str = "refs/boite/kept/";

#[derive(Default)]
pub struct State {
    /// The folders that are being removed. No turn begins in one, and nobody looks into it.
    leaving: Mutex<HashSet<PathBuf>>,
    /// Why the cleanup left the others where they are.
    kept: Mutex<HashMap<PathBuf, cleanup::Kept>>,
    pass: tokio::sync::Mutex<()>,
    scratch: tokio::sync::Mutex<()>,
    /// What the remote of a repository is asked. Two that fetch the same branch at once would fail one another.
    asked: Shared<PathBuf, Option<String>>,
    /// What it said a moment ago, for a person who does not wait.
    heard: Shared<PathBuf, Option<String>>,
    seeds: seed::State,
}

pub fn routes(routes: &mut Routes) {
    routes.call::<List, _>(|ctx, ProjectParams { project_id }| async move {
        listed::shown(ctx.app, &ctx.app.read(|view| view.get(project_id))?).await
    });
    routes.call::<Remove, _>(remove);
    routes.call::<Recoveries, _>(recoveries);
    routes.call::<Cleanup, _>(|ctx, CleanupParams { apply }| async move {
        let mut items = cleanup::all(ctx.app, apply).await?;
        items.extend(scratch::all(ctx.app, apply).await?);
        Ok(Report { applied: apply, items })
    });
    routes.call::<RecoverFolder, _>(recover);
}

/// Has the core look at what can go, from now on.
pub fn start(app: &'static App) -> Result<()> {
    app.write(|tx| {
        cleanup::start(tx)?;
        scratch::start(tx)
    })
}

/// One at a time changes the worktrees of a repository, whichever of its folders a project has.
pub async fn gate(app: &'static App, folder: &str) -> OwnedMutexGuard<()> {
    let common = Git::at(folder).ask(["rev-parse", "--path-format=absolute", "--git-common-dir"]).await;
    let common = common.ok().flatten().map_or_else(|| PathBuf::from(folder), PathBuf::from);
    app.repositories.lock(key(&common).join("worktrees")).await
}

/// A project goes, and with it what is kept ready for its worktrees.
pub fn forget(tx: &mut Tx, project: &Project) -> Result<()> {
    let roots = [make::own_root(project), root(tx, project)?];
    tx.then(move |app| seed::forget(app, roots));
    Ok(())
}

/// Whether anything of a conversation runs, or is about to.
fn is_at_work(app: &'static App, thread: ThreadId) -> bool {
    let has_turn = || app.read(|view| Ok(!turns::is_free(view, thread)?)).unwrap_or(true);
    app.sessions.lock().contains_key(&thread) || app.terminals.has_any(thread) || has_turn()
}

/// Refuses a worktree in which anybody still works, except those that are `giving` it up.
async fn vacant(app: &'static App, project: &Project, one: &Listed, giving: &[ThreadId]) -> Result<()> {
    for holder in listed::holders(app).await?.into_iter().filter(|holder| holder.folder.starts_with(&one.key)) {
        let gives = giving.contains(&holder.id);
        let works = holder.settled.is_none() && !gives;
        let runs = if gives {
            app.terminals.has_any(holder.id) || app.read(|view| Ok(!turns::is_free(view, holder.id)?))?
        } else {
            is_at_work(app, holder.id)
        };
        if works || runs {
            let why =
                if works { "works there: archive it first" } else { "is still running there: wait for it to finish" };
            refuse!(
                {
                    "projectId": project.id,
                    "path": one.path,
                    "threadId": holder.id,
                    "threadTitle": holder.title,
                    "field": "path",
                    "expected": "a worktree no live thread uses"
                },
                "thread \"{}\" ({}) {why} ({})", holder.title, holder.id, one.path
            );
        }
    }
    Ok(())
}

/// A person has one removed. What it would lose is refused, or kept when that person insists.
async fn remove(ctx: Ctx, RemoveParams { project_id, path, force }: RemoveParams) -> Result<Removed> {
    let app = ctx.app;
    let project = app.read(|view| view.get::<Project>(project_id))?;
    listed::has_any(app, &project).await?;
    let _alone = gate(app, &project.path).await;
    let all = listed::read(&project.path).await?;
    let wanted = key(&path);
    let Some(one) = all.iter().find(|one| one.path == path || one.key == wanted) else {
        refuse!(
            { "says": "worktree-gone", "path": path, "projectId": project.id, "field": "path", "expected": "a worktree of this project" },
            "{path} is not a worktree git lists for {}", project.path
        );
    };
    if one.is_main || one.key == key(&project.path) {
        refuse!(
            { "says": "worktree-main", "path": path, "projectId": project.id, "field": "path", "expected": "a linked worktree, not the main checkout" },
            "{path} is the project's own checkout, not a worktree to remove"
        );
    }
    let _leaving = removal::Leaving::new(app, &one.key);
    vacant(app, &project, one, &[]).await?;
    if let Some(other) = nested_worktree(one, &all) {
        refuse_nested(&project, one, &other.path)?;
    }
    checkpoints::settle(app, Path::new(&one.path)).await?;
    let git = Git::at(&project.path).of_person().within(CHECKOUT);
    let missing = !Path::new(&one.path).is_dir();
    let left = if missing { Leftovers::default() } else { Leftovers::of(&Git::at(&one.path)).await? };
    if !missing {
        let (at, folder) = (Git::at(&one.path), Path::new(&one.path));
        let staged = emptied::staged(&at, folder).await?;
        if let Some(file) = emptied::hidden_change(&at, folder, &staged.hidden).await? {
            refuse!(
                {
                    "says": "worktree-hidden", "path": one.path, "file": file, "projectId": project.id,
                    "field": "path", "expected": "a worktree without a change that git status does not show"
                },
                "{file} in {} was changed, and git was told not to look at it (assume-unchanged or skip-worktree). Move \
                 it out of that folder first.",
                one.path
            );
        }
        emptied::has_no_seed(&one.path).await?;
        if let Some(found) = nested_repository(&one.path, &left, staged).await? {
            refuse_nested(&project, one, &found.to_string_lossy())?;
        }
    }
    let dirty = !left.changed.is_empty() || !left.untracked.is_empty();
    let unmerged = listed::is_unmerged(&git, one).await?;
    if !force && (dirty || unmerged) {
        let why = [
            dirty.then_some("This worktree has uncommitted changes."),
            unmerged.then_some("This worktree has commits on no other branch."),
        ];
        refuse!(
            {
                "projectId": project.id,
                "path": path,
                "dirty": dirty,
                "unmerged": unmerged,
                "field": "force",
                "expected": "force: true, or a worktree with nothing to lose"
            },
            "{}", why.into_iter().flatten().collect::<Vec<_>>().join(" ")
        );
    }
    if dirty || unmerged {
        keep(app, &project, one, dirty.then_some(&left)).await?;
    }
    if !missing {
        go(one, force).await?;
    }
    let args = ["worktree", "remove"].into_iter().chain(force.then_some("--force")).chain(["--", &one.path]);
    git.run(args).await.map_err(|error| {
        let problem = error.problem();
        let why = problem.message.split_once(": ").map_or(&*problem.message, |(_, why)| why);
        Error::Refused(format!("git worktree remove failed for {}: {why}", one.path))
    })?;
    let branch_deleted = match &one.branch {
        // Git says no where that would lose a commit.
        Some(branch) => git.ask(["branch", if force { "-D" } else { "-d" }, "--", branch]).await?.is_some(),
        None => false,
    };
    Ok(Removed { ok: true, branch_deleted })
}

/// Has the folder go in one call before git forgets it, where it can. What git would refuse to remove is left to it.
async fn go(one: &Listed, force: bool) -> Result<()> {
    let folder = Path::new(&one.path);
    if seed::own(folder).is_none() {
        return Ok(());
    }
    let git = Git::at(folder);
    let has_modules = || undo::store(folder).is_none_or(|store| store.join("modules").exists());
    let is_refused = !force && (has_modules() || !emptied::staged(&git, folder).await?.gitlinks.is_empty());
    if one.locked.is_some() || is_refused {
        return Ok(());
    }
    // Files that came since the last look count, as they do for git.
    let left = if force { Leftovers::default() } else { Leftovers::of(&git).await? };
    if left.changed.is_empty() && left.untracked.is_empty() {
        seed::remove(folder);
    }
    Ok(())
}

/// Another worktree of the repository that sits inside `one`. Git still lists one whose folder somebody deleted: there is
/// nothing left to keep.
fn nested_worktree<'a>(one: &Listed, all: &'a [Listed]) -> Option<&'a Listed> {
    let is_inside = |other: &&Listed| other.key != one.key && other.key.starts_with(&one.key);
    all.iter().filter(is_inside).find(|other| Path::new(&other.path).exists())
}

/// Another git repository or worktree sitting in a tracked folder, gitlink, ignored folder or untracked folder of `folder`.
async fn nested_repository(folder: &str, left: &Leftovers, staged: emptied::Staged) -> Result<Option<PathBuf>> {
    if staged.dirs.is_empty() && staged.gitlinks.is_empty() && left.ignored.is_empty() && left.untracked.is_empty() {
        return Ok(None);
    }
    let extra: Vec<PathBuf> = left.ignored.iter().chain(&left.untracked).cloned().collect();
    let root = PathBuf::from(folder);
    spawn_blocking(move || {
        let mut real = HashSet::from([Path::new("")]);
        for dir in &staged.dirs {
            let parent = dir.parent().unwrap_or(Path::new(""));
            if !real.contains(parent) {
                continue;
            }
            let path = files::plain(&root.join(dir));
            if !std::fs::symlink_metadata(&path).is_ok_and(|found| found.is_dir()) {
                continue;
            }
            if emptied::is_repository(&path, !staged.tracks_bare(dir)) {
                return Ok(Some(path));
            }
            real.insert(dir.as_path());
        }
        emptied::repository_among(&root, staged.gitlinks.iter().chain(&extra), &staged)
    })
    .await?
}

fn refuse_nested(project: &Project, one: &Listed, nested: &str) -> Result<()> {
    refuse!(
        {
            "says": "worktree-nested",
            "path": one.path,
            "nested": nested,
            "projectId": project.id,
            "field": "path",
            "expected": "a worktree with no other worktree or repository inside it"
        },
        "{} contains another worktree or repository ({nested}). Remove or move it first.",
        one.path
    );
}

/// Commits everything that a removal by force would lose where only [`recoveries`] shows it. Refuses what has no room
/// in a commit of ours.
async fn keep(app: &'static App, project: &Project, one: &Listed, left: Option<&Leftovers>) -> Result<()> {
    let git = Git::at(&project.path);
    let tree = if let Some(left) = left {
        let repository = Repository::open(Path::new(&one.path)).await?;
        let _alone = app.repositories.lock(repository.store.clone()).await;
        let snapshot = repository.snapshot().await?;
        // One that is committed has a copy, whatever our own index has of it.
        if let Some(file) = snapshot.large.keys().find(|file| left.names(file)) {
            let max = LARGE >> 20;
            refuse!(
                {
                    "says": "worktree-uncopied", "path": one.path, "file": file, "max": max, "projectId": project.id,
                    "field": "path", "expected": "a worktree whose changes can all be kept in a commit"
                },
                "Boite can keep no copy of {file} in {}: it is over {max} MB, or a Git filter converts it. Commit it, or \
                 move it out of that folder first.",
                one.path
            );
        }
        snapshot.tree
    } else {
        let head = one.head.as_deref().unwrap_or("HEAD");
        git.line(["rev-parse", "--verify", &format!("{head}^{{tree}}")]).await?
    };
    let mut args = vec!["-c", "user.name=Boite", "-c", "user.email=boite@localhost", "commit-tree", &tree];
    args.extend(one.head.iter().flat_map(|head| ["-p", head]));
    let commit = git.line(args.into_iter().chain(["-m", &one.path])).await?;
    git.run(["update-ref", &format!("{KEPT}{}-{}", Time::now().0, make::random()), &commit]).await.map(drop)
}

/// What was kept of worktrees that are gone: commits, and files that were written while one went.
async fn recoveries(ctx: Ctx, _: Empty) -> Result<Vec<Recovery>> {
    let mut kept = vec![];
    for project in ctx.app.read(|view| view.rows::<Project>("", []))? {
        let roots = [make::own_root(&project), ctx.app.read(|view| root(view, &project))?];
        let more = if roots[0] == roots[1] { 1 } else { 2 };
        kept.extend(roots.iter().take(more).flat_map(|root| removal::saved(root)));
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

/// What a subagent that has ended leaves in its worktree. When that is nothing, the worktree goes.
pub async fn leave(app: &'static App, thread: &Thread) -> Result<Left> {
    let (Some(start), Some(project)) = (&thread.worktree_start, thread.project_id) else {
        return Ok(Left::default());
    };
    let project = app.read(|view| view.get::<Project>(project))?;
    if project.auto_remove_worktrees != Some(false)
        && let Some(one) = removal::over(app, &project, thread, &start.commit).await?
    {
        cleanup::tell(app, &[thread.id], &one, true, None)?;
        return Ok(Left::default());
    }
    let git = Git::at(&thread.cwd);
    let dirty = git.has_own_files().await?;
    let commits = git.line(["rev-list", "--count", &format!("{}..HEAD", start.commit)]).await?;
    let commits = commits.parse().unwrap_or_default();
    let (again, rules) = app.read(|view| Ok((!turns::is_free(view, thread.id)?, settings(view)?.storage_cleanup)))?;
    if commits > 0 || dirty || again || project.auto_remove_worktrees == Some(false) {
        app.write(hasten)?;
        return Ok(Left { commits, dirty, error: None });
    }
    let all = listed::listed(app, &project).await?;
    let own = key(&thread.cwd);
    let Some(one) = all.iter().find(|one| one.key == own && !one.is_main && one.key != key(&project.path)) else {
        return Ok(Left::default());
    };
    let settled = Settled {
        project: &project,
        one,
        folder: host::identity(Path::new(&one.path))?,
        giving: &[thread.id],
        branch: Branch::Proved,
        ignored: rules.worktree_keep_when == KeepWhen::UncommittedChanges,
    };
    match removal::remove(app, &settled, || Ok(())).await {
        Ok(branch_deleted) => cleanup::tell(app, &[thread.id], one, branch_deleted, None)?,
        // It has nothing its parent has to hear of, and the cleanup looks again.
        Err(error) => log!(Info, "kept the worktree {}: {}", one.path, error.problem().message),
    }
    Ok(Left::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// An empty folder of this test alone.
    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("boite-{name}-unit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn nested_worktree_matches_only_children_that_are_there() {
        let base = folder("inside");
        let listed = |path: &str| {
            let key = base.join(path);
            fs::create_dir_all(&key).unwrap();
            Listed { path: key.display().to_string(), key, head: None, branch: None, locked: None, is_main: false }
        };
        let all = ["outer", "outer-more", "outer/cache/inner"].map(listed);
        assert_eq!(nested_worktree(&all[0], &all[..2]), None);
        assert_eq!(nested_worktree(&all[0], &all), Some(&all[2]));
        fs::remove_dir_all(&all[2].key).unwrap();
        assert_eq!(nested_worktree(&all[0], &all), None, "git still lists it, and it is gone");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn repository_in_finds_nested_git_and_stops_at_links() {
        let base = folder("nested");
        let external = base.join("external");
        fs::create_dir_all(external.join(".git")).unwrap();
        let linked = base.join("link");
        host::link_folder(&external, &linked).unwrap();
        let with_slash = files::plain(&PathBuf::from(format!("{}/", linked.display())));
        assert_eq!(emptied::repository_in(&with_slash).unwrap(), None);

        let inside = base.join("cache").join("node_modules").join("inner");
        fs::create_dir_all(inside.join(".git")).unwrap();
        assert_eq!(emptied::repository_in(&base.join("cache")).unwrap(), Some(inside));

        let bare = base.join("mirrors").join("bare.git");
        fs::create_dir_all(bare.join("objects")).unwrap();
        fs::create_dir_all(bare.join("refs")).unwrap();
        fs::write(bare.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        assert_eq!(emptied::repository_in(&base.join("mirrors")).unwrap(), Some(bare));
        let _ = fs::remove_dir_all(&base);
    }
}
