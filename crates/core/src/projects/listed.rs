//! A project put on the list or taken off it. One that comes back is what it was, with the conversations it had.

use super::{
    LONGEST_NAME, edit,
    folders::{drafts_folder, folder, kind, look, on_disk},
    icon, not_drafts, shown,
};
use crate::{
    App, contacts,
    disk::key,
    error::{Result, refuse},
    files,
    mochis::triggers,
    router::Ctx,
    secrets,
    store::{Db, Document, Tx},
    telemetry::Fact,
    threads, worktrees,
};
use api::{
    DONE, Done, ProjectId, ThreadId, Time,
    projects::{AddParams, Added, Looked, Project, ProjectKind, ProjectParams, Removed},
};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

/// What the project of a folder comes back with, if it was taken off the list.
#[derive(Default, Serialize, Deserialize)]
struct Gone(Option<Away>);

impl Document for Gone {
    const NAME: &'static str = "removed";
    /// The path of the folder.
    type Id = String;
}

/// Its conversations wait [on their shelf](threads::shelve).
#[derive(Serialize, Deserialize)]
struct Away {
    project: Project,
    /// Its conversations that were open.
    open: Vec<ThreadId>,
}

/// The project of a folder, however it is written.
pub fn at(db: &Db, folder: &str) -> Result<Option<Project>> {
    let all = db.rows::<Project>("", [])?;
    Ok(all.into_iter().find(|project| key(&project.path) == key(folder)))
}

/// The one that was taken off the list.
fn gone(db: &Db, folder: &str) -> Result<Option<Away>> {
    let Some(path) = all_gone(db)?.into_iter().find(|path| key(path) == key(folder)) else { return Ok(None) };
    if let Some(away) = Gone::of(db, path.clone())?.0 {
        return Ok(Some(away));
    }
    // Nobody can read what it was. Its conversations know whose they are, and come back with it, all of them archived.
    let its = "SELECT project FROM shelved WHERE data ->> 'cwd' = ?1
                  OR substr(data ->> 'cwd', 1, length(?1) + 1) IN (?1 || '/', ?1 || '\')
               ORDER BY data ->> 'cwd' = ?1 DESC, rowid DESC LIMIT 1";
    let Some(id) = db.one::<ProjectId>(its, [&path])? else { return Ok(None) };
    let is_taken = db.find::<Project>(id)?.is_some();
    let name = Path::new(&path).file_name().map_or_else(|| path.clone(), |name| name.to_string_lossy().into());
    let project = Project { id, ..blank(Time::now(), name, path) };
    Ok((!is_taken).then_some(Away { project, open: vec![] }))
}

/// The folders of those.
fn all_gone(db: &Db) -> Result<Vec<String>> {
    db.all("SELECT substr(id, length('removed/') + 1) FROM documents WHERE id GLOB 'removed/*'", [], |row| row.get(0))
}

/// A folder as a project of it was once written, where the disk of a Mac now spells it otherwise.
fn spelled(db: &Db, folder: String) -> Result<String> {
    if !cfg!(target_os = "macos") || at(db, &folder)?.is_some() {
        return Ok(folder);
    }
    let listed = db.rows::<Project>("", [])?.into_iter().map(|project| project.path);
    let former = listed.chain(all_gone(db)?).find(|path| on_disk(Path::new(path)) == Path::new(&folder));
    Ok(former.unwrap_or(folder))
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
    // Whether there is anything at a place that is not for a device stays unsaid.
    let may_have = |folder: &Path| if ctx.caller.is_guest() { files::refuse_project(ctx.app, folder) } else { Ok(()) };
    let folder = folder(&path, may_have)?;
    let name = name.unwrap_or_default();
    let name = name.trim();
    if name.encode_utf16().count() > LONGEST_NAME {
        let expected = format!("a string of up to {LONGEST_NAME} characters after trimming");
        refuse!({ "field": "name", "expected": expected }, "projects.add.name must be {expected}");
    }
    let kind = kind(&folder.to_string_lossy());
    register(ctx, &folder, Some(name).filter(|name| !name.is_empty()), kind, also)
}

fn register(
    ctx: Ctx,
    folder: &Path,
    name: Option<&str>,
    kind: Option<ProjectKind>,
    also: impl FnOnce(&mut Tx, &Project) -> Result<()>,
) -> Result<Project> {
    let path = folder.to_string_lossy().into_owned();
    // It is there, or nobody would be here.
    let looked = look(folder, Looked { repository: false, missing: None });
    ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| {
        let path = spelled(tx, path)?;
        if kind == Some(ProjectKind::Drafts) {
            // Where a person has their documents may change.
            let all = tx.rows::<Project>("", [])?.into_iter();
            for former in all.filter(|project| project.kind == kind && key(&project.path) != key(&path)) {
                edit(tx, former.id, |project| project.kind = None)?;
            }
        }
        if let Some(known) = at(tx, &path)? {
            let was = Looked { repository: known.repository, missing: known.missing };
            if known.archived.is_none() && was == looked && known.kind == kind {
                return shown(tx, known);
            }
            return edit(tx, known.id, |project| {
                (project.archived, project.repository, project.missing) = (None, looked.repository, None);
                project.kind = kind;
            });
        }
        let (project, open) = match gone(tx, &path)? {
            Some(Away { project, open }) => {
                let name = name.map_or_else(|| project.name.clone(), Into::into);
                (Project { name, kind, archived: None, repository: looked.repository, missing: None, ..project }, open)
            }
            None => {
                let own = || folder.file_name().map_or_else(|| path.clone(), |name| name.to_string_lossy().into());
                let name = name.map_or_else(own, Into::into);
                (Project { kind, repository: looked.repository, ..blank(tx.now, name, path.clone()) }, vec![])
            }
        };
        tx.put(&project)?;
        Gone::forget(tx, project.path.clone())?;
        threads::unshelve(tx, project.id, &open)?;
        let project = shown(tx, project)?;
        tx.emit(&Added(project.clone()));
        tx.project_told(project.id);
        let app = tx.app;
        tx.live(move |_| _ = app.telemetry.count(&Fact::Project));
        also(tx, &project)?;
        if kind.is_none() {
            let id = project.id;
            // Nobody waits for it.
            tx.then(move |app| icon::look_later(app, vec![id]));
        }
        Ok(project)
    })
}

/// Takes over a project that was off the list of the core before this one, with the conversations that were open in it.
pub fn take_over(tx: &mut Tx, project: Project, open: Vec<ThreadId>) -> Result<()> {
    let path = project.path.clone();
    if at(tx, &path)?.is_some() || Gone::of(tx, path.clone())?.0.is_some() {
        return Ok(());
    }
    Gone(Some(Away { project, open })).put(tx, path)
}

/// What became of a project in the Boite before this one, and the name it has here. One that is off the list here is on
/// it again, with the conversations it had.
pub fn follow(tx: &mut Tx, there: Project) -> Result<ProjectId> {
    let known = at(tx, &there.path)?;
    let away = if known.is_none() { gone(tx, &there.path)? } else { None };
    let (known, open) = match (known, away) {
        (Some(known), _) => (known, None),
        (None, Some(Away { project, open })) => (project, Some(open)),
        (None, None) => (Project { kind: kind(&there.path), ..there.clone() }, None),
    };
    let (id, path) = (known.id, known.path.clone());
    let Project { name, archived, worktree_default, category, .. } = there;
    let (auto_remove_worktrees, auto_archive_merged_pr) = (there.auto_remove_worktrees, there.auto_archive_merged_pr);
    tx.put(&Project {
        name,
        archived,
        worktree_default,
        auto_remove_worktrees,
        auto_archive_merged_pr,
        category,
        ..known
    })?;
    let Some(open) = open else { return Ok(id) };
    Gone::forget(tx, path)?;
    threads::unshelve(tx, id, &open)?;
    Ok(id)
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
    let Some(folder) = drafts_folder() else {
        refuse!({ "says": "home-none" }, "This machine has no home folder: set BOITE_DRAFTS_DIR.")
    };
    if let Err(error) = fs::create_dir_all(&folder) {
        refuse!({ "path": folder }, "the drafts folder cannot be made: {error}");
    }
    register(ctx, &folder, Some("Drafts"), Some(ProjectKind::Drafts), |_, _| Ok(()))
}

/// Takes a project off the list, its conversations put away. Its folder is not touched, and adding it again brings
/// all of it back.
pub fn remove(tx: &mut Tx, ProjectParams { project_id }: ProjectParams) -> Result<Done> {
    let project =
        not_drafts(tx, project_id, "the drafts project cannot be removed: a thread with no folder lands in it")?;
    let open = threads::shelve(tx, project_id)?;
    let path = project.path.clone();
    worktrees::forget(tx, &project)?;
    Gone(Some(Away { project, open })).put(tx, path)?;
    contacts::closed(tx, project_id)?;
    tx.remove::<Project>(project_id)?;
    secrets::project_over(tx, project_id);
    tx.then(triggers::files::follow);
    tx.emit(&Removed { project_id });
    Ok(DONE)
}
