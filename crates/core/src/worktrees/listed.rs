//! What git says of the worktrees of a project, who works in each, and what removing it would lose.

use super::{base, gate};
use crate::{
    App, disk,
    error::{Result, refuse},
    files,
    git::{Git, records},
    projects,
    store::Db,
};
use api::{ThreadId, Time, projects::Project, worktrees::Worktree};
use futures_util::{StreamExt, TryStreamExt, stream};
use host::task::spawn_blocking;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};
use tokio::fs;

/// Reads that decide nothing see the commits as they were made, and fetch none.
const AS_MADE: [&str; 2] = ["--no-replace-objects", "--no-lazy-fetch"];

/// A worktree as git lists it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Listed {
    pub path: String,
    /// The folder itself, whatever name leads to it.
    pub key: PathBuf,
    pub head: Option<String>,
    pub branch: Option<String>,
    /// Why somebody keeps git from removing it, which can be left empty.
    pub locked: Option<String>,
    pub is_main: bool,
}

/// A conversation, by the folder it works in or worked in.
pub(super) struct Holder {
    pub id: ThreadId,
    pub title: String,
    pub folder: PathBuf,
    pub archived: bool,
    /// Since when it is archived or deleted.
    pub settled: Option<Time>,
    pub updated: Time,
    /// Something runs in it, or waits to.
    pub is_busy: bool,
    pub is_child: bool,
    pub is_deleted: bool,
}

/// What the names of a folder have in common, also when it is gone.
pub(super) fn key(path: impl AsRef<Path>) -> PathBuf {
    let path = path.as_ref();
    disk::key(&files::landing(path).unwrap_or_else(|| files::plain(path)).to_string_lossy()).into()
}

/// Refuses a project that has no repository of its own, or no folder.
pub(super) async fn has_any(app: &'static App, project: &Project) -> Result<()> {
    projects::there_is(app, project).await?;
    if !has_git(project).await {
        refuse!(
            {
                "projectId": project.id,
                "path": project.path,
                "field": "projectId",
                "expected": "a project that is a git repository"
            },
            "{} is not a git repository: it has no worktrees", project.path
        );
    }
    Ok(())
}

/// Every worktree of a project, the main one too.
pub(super) async fn listed(app: &'static App, project: &Project) -> Result<Vec<Listed>> {
    has_any(app, project).await?;
    let _alone = gate(app, &project.path).await;
    read(&project.path).await
}

/// Whether the folder of a project is a checkout itself, and not only in one.
pub(super) async fn has_git(project: &Project) -> bool {
    project.kind.is_none() && fs::try_exists(Path::new(&project.path).join(".git")).await.unwrap_or_default()
}

/// The same for who passed the gate of the repository.
pub(super) async fn read(repository: &str) -> Result<Vec<Listed>> {
    Ok(parse(&Git::at(repository).run(["worktree", "list", "--porcelain", "-z"]).await?))
}

fn parse(output: &[u8]) -> Vec<Listed> {
    let mut all: Vec<Listed> = vec![];
    for record in records(output) {
        let record = String::from_utf8_lossy(record);
        let (name, value) = record.split_once(' ').unwrap_or((&*record, ""));
        if name == "worktree" {
            let is_main = all.is_empty();
            // Git writes `/` on every system.
            let path = files::plain(Path::new(value)).to_string_lossy().into_owned();
            let key = key(&path);
            all.push(Listed { path, key, head: None, branch: None, locked: None, is_main });
            continue;
        }
        let Some(last) = all.last_mut() else { continue };
        match name {
            // A branch without a commit has zeros.
            "HEAD" => last.head = Some(value.to_string()).filter(|head| head.contains(|digit| digit != '0')),
            "branch" => last.branch = Some(value.trim_start_matches("refs/heads/").into()),
            "locked" => last.locked = Some(value.into()),
            "bare" => last.is_main = true,
            _ => {}
        }
    }
    all
}

/// Every conversation there is or was until it is gone for good, by its folder.
pub(super) async fn holders(app: &'static App) -> Result<Vec<Holder>> {
    // A folder may be on a machine that is away, which takes long to tell. Neither a request nor the journal waits.
    spawn_blocking(move || {
        let cwds = "SELECT data ->> 'cwd' FROM threads INDEXED BY threads_folder
                    UNION SELECT data ->> 'cwd' FROM trash INDEXED BY trash_folder";
        let cwds = app.read(|view| view.all(cwds, [], |row| row.get::<_, String>(0)))?;
        let folders = cwds.into_iter().map(|cwd| (cwd.clone(), key(cwd))).collect();
        app.read(|view| standing(view, folders))
    })
    .await?
}

/// The same, given where the folders lie.
fn standing(db: &Db, mut folders: HashMap<String, PathBuf>) -> Result<Vec<Holder>> {
    let sql = "SELECT id, data ->> 'title', data ->> 'cwd', data ->> 'archived', data ->> 'updatedAt',
                      coalesce(at, iif(data ->> 'archived', coalesce(data ->> 'archivedAt', data ->> 'updatedAt'), NULL)),
                      coalesce(data ->> 'parentThreadId', '') <> '', at IS NOT NULL,
                      data ->> 'status' NOT IN ('idle', 'error')
               FROM (SELECT id, data, NULL AS at FROM threads UNION ALL SELECT id, data, at FROM trash)";
    db.all(sql, [], |row| {
        let cwd = row.get::<_, String>(2)?;
        let folder = folders.entry(cwd).or_insert_with_key(|cwd| key(cwd)).clone();
        Ok(Holder {
            id: row.get(0)?,
            title: row.get(1)?,
            folder,
            archived: row.get::<_, Option<bool>>(3)?.unwrap_or_default(),
            updated: row.get(4)?,
            settled: row.get(5)?,
            is_child: row.get(6)?,
            is_deleted: row.get(7)?,
            is_busy: row.get(8)?,
        })
    })
}

/// The worktrees of a project for a person, and never the one it is itself.
pub(super) async fn shown(app: &'static App, project: &Project) -> Result<Vec<Worktree>> {
    let all = listed(app, project).await?;
    let (own, holders) = (key(&project.path), holders(app).await?);
    let bases = defaults(&Git::at(&project.path)).await.unwrap_or_default();
    let others = all.iter().filter(|one| !one.is_main && one.key != own);
    let looks = others.map(|one| describe(app, project, one, &holders, Some(&bases)));
    // Each walks a tree: four at once keep the disk busy and the machine free.
    stream::iter(looks.collect::<Vec<_>>()).buffered(4).try_collect().await
}

/// One of them. Whether the default branch has what it did is only asked for when `bases` are given.
pub(super) async fn describe(
    app: &'static App,
    project: &Project,
    one: &Listed,
    holders: &[Holder],
    bases: Option<&[(String, String)]>,
) -> Result<Worktree> {
    let is_leaving = || app.worktrees.leaving.lock().contains(&one.key);
    let is_there = || Path::new(&one.path).is_dir() && !is_leaving();
    let mut missing = !is_there();
    let dirty = if missing {
        false
    } else {
        Git::at(&one.path).is_dirty().await.or_else(|error| {
            missing = !is_there();
            if missing { Ok(false) } else { Err(error) }
        })?
    };
    let git = Git::at(&project.path);
    let unmerged = is_unmerged(&git, one).await?;
    let applied = match (bases, &one.head) {
        (Some(bases), Some(head)) if unmerged => is_applied(&git, head, one.branch.as_deref(), bases).await,
        _ => false,
    };
    let here = || holders.iter().filter(|holder| !holder.is_deleted && holder.folder.starts_with(&one.key));
    let holder = here().find(|holder| !holder.archived).or_else(|| here().next());
    Ok(Worktree {
        path: one.path.clone(),
        branch: one.branch.clone(),
        dirty,
        unmerged,
        applied,
        missing,
        thread_id: holder.map(|holder| holder.id),
        thread_title: holder.map(|holder| holder.title.clone()),
        thread_archived: holder.is_some_and(|holder| holder.archived),
    })
}

/// Whether it is at a commit that no other branch has, here or on a remote.
pub(super) async fn is_unmerged(git: &Git, one: &Listed) -> Result<bool> {
    let Some(head) = &one.head else { return Ok(false) };
    let own = one.branch.iter().map(|branch| format!("--exclude={branch}"));
    let lonely = ["--no-replace-objects", "rev-list", "--max-count=1", head, "--not"].map(String::from);
    let all = lonely.into_iter().chain(own).chain(["--branches".into(), "--remotes".into()]);
    Ok(!git.run(all).await?.is_empty())
}

/// The default branch, as the remote had it when somebody last asked and as it is here: names and commits.
async fn defaults(git: &Git) -> Result<Vec<(String, String)>> {
    let mut names = vec![];
    if let Some(remote) = base::remote(git).await? {
        let prefix = format!("refs/remotes/{remote}/");
        let followed = git.ask(["symbolic-ref", "--quiet", &format!("{prefix}HEAD")]).await?;
        if let Some(branch) = followed.as_deref().and_then(|name| name.strip_prefix(&prefix)) {
            names = vec![format!("{prefix}{branch}"), format!("refs/heads/{branch}")];
        }
    }
    let is_told = !names.is_empty();
    if !is_told {
        let configured = git.ask(["config", "--get", "init.defaultBranch"]).await?;
        let usual = configured.into_iter().chain(["main".into(), "master".into()]);
        names = usual.map(|name| format!("refs/heads/{name}")).collect();
    }
    let mut found: Vec<(String, String)> = vec![];
    for name in names {
        if let Some(commit) = base::commit(git, &name).await? {
            found.push((name, commit));
        }
        if !is_told && !found.is_empty() {
            break;
        }
    }
    Ok(found)
}

/// Whether the default branch has every file as a head left it, by other commits: it was squashed, or picked. That
/// proves nothing of what was in between. What git cannot tell is a no.
async fn is_applied(git: &Git, head: &str, own: Option<&str>, bases: &[(String, String)]) -> bool {
    let own = own.map(|own| format!("refs/heads/{own}"));
    for (_, base) in bases.iter().filter(|(name, _)| own.as_ref() != Some(name)) {
        let fork = git.ask(AS_MADE.into_iter().chain(["merge-base", base, head])).await;
        let Ok(Some(fork)) = fork else { continue };
        let (Ok(did), Ok(differs)) = (changed(git, &fork, head).await, changed(git, base, head).await) else {
            continue;
        };
        if did.is_disjoint(&differs) {
            return true;
        }
    }
    false
}

/// The files that two commits have not alike.
async fn changed(git: &Git, from: &str, to: &str) -> Result<HashSet<Vec<u8>>> {
    let diff = ["diff-tree", "-r", "-z", "--no-renames", "--name-only", "--ignore-submodules=none", from, to];
    let output = git.run(AS_MADE.into_iter().chain(diff)).await?;
    Ok(records(&output).map(<[u8]>::to_vec).collect())
}

/// Where a project fetches from, or nothing when git names no repository a pull request can be in.
pub(super) async fn fetched(project: &Project) -> Option<HashSet<String>> {
    let said = Git::at(&project.path).run(["remote", "-v"]).await.ok()?;
    let said = String::from_utf8_lossy(&said).into_owned();
    let urls = said.lines().filter_map(|line| line.strip_suffix(" (fetch)")?.split_once('\t'));
    let found: HashSet<_> = urls.filter_map(|(_, url)| crate::pulls::repository_of(url)).collect();
    (!found.is_empty()).then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_of_git_names_every_worktree() {
        let output = b"worktree /srv/p\0bare\0\0worktree /srv/a\nb\0HEAD 01ab\0branch refs/heads/x/y\0locked usb stick\0\0\
                       worktree /srv/c\0HEAD 0000\0branch refs/heads/new\0\0worktree /srv/d\0HEAD 02\0detached\0locked\0\0";
        let known: Vec<_> =
            parse(output).into_iter().map(|one| (one.path, one.head, one.branch, one.locked, one.is_main)).collect();
        let some = |text: &str| Some(text.to_string());
        // Git writes slashes everywhere, and nobody else on Windows does.
        let at = |path: &str| path.replace('/', std::path::MAIN_SEPARATOR_STR);
        let expected = [
            (at("/srv/p"), None, None, None, true),
            (at("/srv/a\nb"), some("01ab"), some("x/y"), some("usb stick"), false),
            (at("/srv/c"), None, some("new"), None, false),
            (at("/srv/d"), some("02"), None, some(""), false),
        ];
        assert_eq!(known, expected);
    }
}
