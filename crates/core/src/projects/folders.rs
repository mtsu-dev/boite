//! The folders of the projects on the disk: what one is, where the drafts are, and those a person looks through to add
//! one.

use super::edit;
use crate::{
    App,
    error::{Error, Result, log},
};
use api::{
    ProjectId,
    projects::{Browsed, Folder, Looked, Project, ProjectKind},
};
use serde_json::json;
use std::{
    env, fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// Why a folder cannot be a project, in a form a client explains by itself.
pub(super) fn unfit(path: &Path, reason: &str, why: &str) -> Error {
    let data = json!({ "field": "path", "path": path, "reason": reason, "expected": "a readable folder" });
    Error::Because(format!("{} {why}.", path.display()), data)
}

pub fn folder(path: &str) -> Result<PathBuf> {
    let folder = Path::new(path);
    if !folder.is_absolute() {
        return Err(unfit(folder, "relative", "is not a folder: projects.add.path must be an absolute path"));
    }
    // Without `..` or a slash at the end, whatever was typed.
    let folder = std::path::absolute(folder)?.components().collect::<PathBuf>();
    match fs::read_dir(&folder) {
        Ok(_) => Ok(folder),
        Err(error) => Err(match error.kind() {
            ErrorKind::NotFound => unfit(&folder, "missing", "does not exist"),
            ErrorKind::NotADirectory => unfit(&folder, "not-a-folder", "is not a folder"),
            _ => unfit(&folder, "unreadable", "cannot be read"),
        }),
    }
}

pub(super) fn look(folder: &Path) -> Looked {
    let repository = folder.ancestors().any(|folder| folder.join(".git").exists());
    // A disk that does not answer has not lost the folder.
    let missing = fs::metadata(folder).is_err_and(|error| error.kind() == ErrorKind::NotFound);
    Looked { repository, missing: missing.then_some(true) }
}

/// Looks at the folder of a project, and tells the clients when it is not as it was.
pub(super) fn look_again(app: &'static App, id: ProjectId) -> Result<Looked> {
    let known = app.read(|view| view.get::<Project>(id))?;
    let looked = look(Path::new(&known.path));
    if looked != (Looked { repository: known.repository, missing: known.missing }) {
        app.write(|tx| {
            edit(tx, id, |project| (project.repository, project.missing) = (looked.repository, looked.missing))
        })?;
    }
    Ok(looked)
}

pub(super) fn look_at_all(app: &'static App) {
    let looked = app
        .read(|view| view.rows::<Project>("", []))
        .and_then(|projects| projects.iter().try_for_each(|project| look_again(app, project.id).map(drop)));
    if let Err(error) = looked {
        log!("projects: {error:?}");
    }
}

pub(super) fn browse(path: Option<String>) -> Result<Browsed> {
    let home = || env::home_dir().map(|home| home.to_string_lossy().into_owned());
    let folder = folder(&path.filter(|path| !path.is_empty()).or_else(home).unwrap_or_else(|| "/".into()))?;
    let mut directories: Vec<_> = fs::read_dir(&folder)?
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .map(|entry| Folder {
            name: entry.file_name().to_string_lossy().into(),
            path: entry.path().to_string_lossy().into(),
        })
        .collect();
    directories.sort_by_cached_key(|folder| folder.name.to_lowercase());
    let parent = folder.parent().map(|parent| parent.to_string_lossy().into());
    Ok(Browsed { path: folder.to_string_lossy().into(), parent, directories })
}

pub(super) fn drafts_folder() -> Option<PathBuf> {
    let chosen = env::var_os("BOITE_DRAFTS_DIR").filter(|chosen| !chosen.is_empty()).map(PathBuf::from);
    let folder = chosen.or_else(|| Some(env::home_dir()?.join("Documents").join("Boite")))?;
    Some(folder.components().collect())
}

/// What the project of a folder is, when it is not like the others.
pub fn kind(path: &str) -> Option<ProjectKind> {
    drafts_folder().is_some_and(|folder| folder == Path::new(path)).then_some(ProjectKind::Drafts)
}

/// The folder a new conversation works in when nobody chose one: in the drafts, one of its own.
pub fn folder_of(project: &Project) -> Result<String> {
    if project.kind != Some(ProjectKind::Drafts) {
        return Ok(project.path.clone());
    }
    let name = String::from_utf8_lossy(&api::random::<8>("")).into_owned();
    let folder = Path::new(&project.path).join(name);
    fs::create_dir_all(&folder)?;
    Ok(folder.to_string_lossy().into())
}
