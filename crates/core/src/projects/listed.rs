//! A project put on the list or taken off it. One that comes back is what it was, with the conversations it had.

use super::{
    LONGEST_NAME, edit, find_icon,
    folders::{drafts_folder, folder, look, unfit},
    named, not_drafts,
};
use crate::{
    App,
    error::{Result, log, refuse},
    files,
    mochis::triggers,
    router::Ctx,
    store::{Db, Document, Tx},
    threads,
};
use api::{
    DONE, Done, ProjectId, ThreadId, Time,
    projects::{AddParams, Added, Looked, Project, ProjectKind, ProjectParams, Removed},
    threads::{ArchiveParams as ArchiveThread, Thread},
};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};
use tokio::task::spawn_blocking;

/// What the project of a folder comes back with, if it was taken off the list.
#[derive(Default, Serialize, Deserialize)]
struct Gone(Option<Away>);

impl Document for Gone {
    const NAME: &'static str = "removed";
    /// The path of the folder.
    type Id = String;
}

#[derive(Serialize, Deserialize)]
struct Away {
    project: Project,
    /// The conversations that were open.
    open: Vec<ThreadId>,
}

/// The project of a folder.
pub fn at(db: &Db, folder: &str) -> Result<Option<Project>> {
    Ok(db.rows("WHERE data ->> 'path' = ?1", [folder])?.pop())
}

/// The path of a folder as the list has it, when that leads there through a link. An agent asks with the one that has
/// none, for this is what the system says of where it is.
pub fn listed(app: &'static App, folder: &Path) -> Result<String> {
    let given = folder.to_string_lossy().into_owned();
    let mut projects = app.read(|view| view.rows::<Project>("", []))?;
    let Ok(real) = host::real(folder) else { return Ok(given) };
    projects.retain(|project| project.path == given || host::real(Path::new(&project.path)).is_ok_and(|it| it == real));
    let is_given = projects.iter().any(|project| project.path == given);
    Ok(projects.pop().filter(|_| !is_given).map_or(given, |project| project.path))
}

/// A folder is one project however many times it is added. `also` is what goes with it, or nothing is added.
pub fn add(
    ctx: Ctx,
    AddParams { path, name }: AddParams,
    also: impl FnOnce(&mut Tx, &Project) -> Result<()>,
) -> Result<Project> {
    let folder = folder(&path)?;
    if ctx.caller.is_guest() && files::holds_logins(ctx.app, &folder) {
        let why =
            "holds logins of this machine, and a paired device does not add boite's data folder or another of those";
        return Err(unfit(&folder, "device-kept", why));
    }
    let name = name.map(|name| named(&name, LONGEST_NAME)).transpose()?;
    register(ctx, &folder, name, None, also)
}

fn register(
    ctx: Ctx,
    folder: &Path,
    name: Option<String>,
    kind: Option<ProjectKind>,
    also: impl FnOnce(&mut Tx, &Project) -> Result<()>,
) -> Result<Project> {
    let path = folder.to_string_lossy().into_owned();
    let Looked { repository, .. } = look(folder);
    let (project, is_new) = ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| {
        if let Some(known) = at(tx, &path)? {
            return Ok((edit(tx, known.id, |project| project.archived = None)?, false));
        }
        let (project, is_new) = match Gone::of(tx, path.clone())?.0 {
            Some(away) => (bring_back(tx, away, repository)?, false),
            None => {
                let folder_name = folder.file_name().map_or_else(|| path.clone(), |name| name.to_string_lossy().into());
                let new = Project { kind, repository, ..blank(tx.now, name.unwrap_or(folder_name), path) };
                tx.put(&new)?;
                tx.emit(&Added(new.clone()));
                (new, true)
            }
        };
        also(tx, &project)?;
        Ok((project, is_new))
    })?;
    if is_new && kind.is_none() {
        // Nobody waits for it.
        spawn_blocking(move || find_icon(ctx.app, project.id).inspect_err(|error| log!("icon: {error:?}")));
    }
    Ok(project)
}

/// Puts a project back on the list, and opens the conversations that were open.
fn bring_back(tx: &mut Tx, Away { project, open }: Away, repository: bool) -> Result<Project> {
    let project = Project { archived: None, repository, missing: None, ..project };
    tx.put(&project)?;
    tx.emit(&Added(project.clone()));
    Gone::forget(tx, project.path.clone())?;
    for thread_id in open {
        if tx.find::<Thread>(thread_id)?.is_some() {
            threads::archive(tx, ArchiveThread { thread_id, archived: Some(false), only_if_idle: false })?;
        }
    }
    Ok(project)
}

/// A project as it begins, before anybody chose more than where it is and its name.
fn blank(now: Time, name: String, path: String) -> Project {
    Project {
        id: ProjectId::new(),
        name,
        path,
        created_at: now,
        repository: false,
        missing: None,
        kind: None,
        archived: None,
        worktree_default: None,
        auto_remove_worktrees: None,
        auto_archive_merged_pr: None,
        icon: None,
        category: None,
        archived_threads: None,
        done_threads: None,
        archived_activity_at: None,
    }
}

/// The project of the conversations that are about none, made when first asked for.
pub fn drafts(ctx: Ctx) -> Result<Project> {
    let Some(folder) = drafts_folder() else { refuse!("This machine has no home folder: set BOITE_DRAFTS_DIR.") };
    if let Err(error) = fs::create_dir_all(&folder) {
        refuse!("The folder of the drafts, {}, could not be made: {error}.", folder.display());
    }
    register(ctx, &folder, Some("Drafts".into()), Some(ProjectKind::Drafts), |_, _| Ok(()))
}

/// Takes a project off the list, its conversations put away. Its folder is not touched, and adding it again brings
/// all of it back.
pub(super) fn remove(tx: &mut Tx, ProjectParams { project_id }: ProjectParams) -> Result<Done> {
    let project = not_drafts(tx, project_id)?;
    let open = tx.all("SELECT id FROM threads WHERE project = ?1 AND NOT archived", [project_id], |row| row.get(0))?;
    for &thread_id in &open {
        threads::archive(tx, ArchiveThread { thread_id, archived: Some(true), only_if_idle: false })?;
    }
    let path = project.path.clone();
    Gone(Some(Away { open, project })).put(tx, path)?;
    tx.remove::<Project>(project_id)?;
    tx.then(triggers::files::follow);
    tx.emit(&Removed { project_id });
    Ok(DONE)
}
