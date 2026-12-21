//! Projects: the folders Boite works in.

use crate::{
    error::{Result, refuse},
    router::Routes,
    store::{Row, Tx},
};
use api::{
    DONE, Done, ProjectId,
    projects::{Add, AddParams, Added, List, Project, ProjectParams, Remove, Removed, Rename, RenameParams, Updated},
};
use std::path::{Path, absolute};

impl Row for Project {
    const TABLE: &'static str = "projects";
    const NAME: &'static str = "project";
    type Id = ProjectId;

    fn id(&self) -> ProjectId {
        self.id
    }

    fn written(&self, _: String, tx: &mut Tx) {
        tx.emit(&Updated(self.clone()));
    }
}

pub fn routes(routes: &mut Routes) {
    routes.read::<List>(|view, _| view.rows("ORDER BY rowid", []));
    routes.write::<Add>(add);
    routes.write::<Rename>(|tx, RenameParams { project_id, name }| {
        tx.edit(project_id, |project: &mut Project| project.name = name)
    });
    routes.write::<Remove>(remove);
}

/// A folder is one project however many times it is added.
fn add(tx: &mut Tx, AddParams { path, name }: AddParams) -> Result<Project> {
    let folder = absolute(&path)?;
    if !folder.is_dir() {
        refuse!("There is no folder {path}.");
    }
    let path = folder.to_string_lossy().trim_end_matches(['/', '\\']).to_string();
    if let Some(project) = tx.rows::<Project>("WHERE data ->> 'path' = ?1", [&path])?.pop() {
        return Ok(project);
    }
    let folder_name = folder.file_name().map_or_else(|| path.clone(), |name| name.to_string_lossy().into());
    let project = Project {
        id: ProjectId::new(),
        name: name.unwrap_or(folder_name),
        repository: in_repository(&folder),
        path,
        created_at: tx.now,
        archived: None,
    };
    tx.put(&project)?;
    tx.emit(&Added(project.clone()));
    Ok(project)
}

fn in_repository(folder: &Path) -> bool {
    folder.ancestors().any(|folder| folder.join(".git").exists())
}

/// Takes a project off the list. Its folder is not touched.
fn remove(tx: &mut Tx, ProjectParams { project_id }: ProjectParams) -> Result<Done> {
    let running = tx.one::<u32>("SELECT count(*) FROM threads WHERE project = ?1 AND NOT archived", [project_id])?;
    if running > Some(0) {
        refuse!("Archive the conversations of this project first.");
    }
    if tx.remove::<Project>(project_id)? {
        tx.emit(&Removed { project_id });
    }
    Ok(DONE)
}
