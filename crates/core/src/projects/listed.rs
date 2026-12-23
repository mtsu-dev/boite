//! A project put on the list or taken off it. One that comes back is what it was, with the conversations it had.

use super::{
    LONGEST_NAME, edit, find_icon,
    folders::{drafts_folder, folder, look},
    named, not_drafts, one,
};
use crate::{
    App, contacts,
    error::{Result, log, refuse},
    files,
    mochis::triggers,
    router::Ctx,
    secrets,
    store::{Db, Document, Tx},
    telemetry::Fact,
    threads,
};
use api::{
    DONE, Done, ProjectId, ThreadId, Time,
    projects::{AddParams, Added, Looked, Project, ProjectKind, ProjectParams, Removed},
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
    if ctx.caller.is_guest() {
        files::refuse_project(ctx.app, &folder)?;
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
            Some(away) => (bring_back(tx, away, name, repository)?, false),
            None => {
                let folder_name = folder.file_name().map_or_else(|| path.clone(), |name| name.to_string_lossy().into());
                let new = Project { kind, repository, ..blank(tx.now, name.unwrap_or(folder_name), path) };
                tx.put(&new)?;
                added(tx, &new);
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

fn added(tx: &mut Tx, project: &Project) {
    tx.emit(&Added(project.clone()));
    let app = tx.app;
    tx.live(move |_| _ = app.telemetry.count(&Fact::Project));
}

/// Puts a project back on the list, under another name if it is given one, and opens the conversations that were open.
fn bring_back(tx: &mut Tx, away: Away, name: Option<String>, repository: bool) -> Result<Project> {
    let Away { project, open } = away;
    let name = name.unwrap_or(project.name);
    let project = Project { name, archived: None, repository, missing: None, ..project };
    tx.put(&project)?;
    added(tx, &project);
    Gone::forget(tx, project.path.clone())?;
    threads::unshelve(tx, project.id, &open)?;
    // With its conversations counted.
    Ok(one(tx, project.id)?.unwrap_or(project))
}

/// Takes over a project that was off the list of the core before this one, with the conversations that were open in it.
pub fn take_over(tx: &mut Tx, project: Project, open: Vec<ThreadId>) -> Result<()> {
    let path = project.path.clone();
    if at(tx, &path)?.is_some() || Gone::of(tx, path.clone())?.0.is_some() {
        return Ok(());
    }
    Gone(Some(Away { project, open })).put(tx, path)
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
    let project = not_drafts(tx, project_id, "cannot be removed: a thread with no folder lands in it")?;
    let open = threads::shelve(tx, project_id)?;
    let path = project.path.clone();
    Gone(Some(Away { open, project })).put(tx, path)?;
    contacts::closed(tx, project_id)?;
    tx.remove::<Project>(project_id)?;
    secrets::project_over(tx, project_id);
    tx.then(triggers::files::follow);
    tx.emit(&Removed { project_id });
    Ok(DONE)
}
