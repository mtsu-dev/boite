//! The folders of the projects on the disk: what one is, where the drafts are, and those a person looks through to add
//! one.

use super::edit;
use crate::{
    App,
    error::{Error, Result, log, refuse},
};
use api::{
    ProjectId,
    projects::{Browsed, Folder, Looked, Project, ProjectKind},
};
use jiff::{Zoned, civil::Date};
use serde_json::json;
use std::{
    env, fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

const NO_FOLDER: &str = "a project path must be an existing directory";

/// Why a folder cannot be a project, in a form a client explains by itself.
pub(super) fn unfit(path: &Path, reason: &str, why: String) -> Error {
    let data = json!({ "field": "path", "path": path, "reason": reason, "expected": "a readable folder" });
    Error::Because(why, data)
}

pub fn folder(path: &str) -> Result<PathBuf> {
    let folder = Path::new(path);
    if !folder.is_absolute() {
        let why = format!("projects.add.path must be an absolute path to an existing directory, got {path}");
        return Err(unfit(folder, "relative", why));
    }
    // Without `..` or a slash at the end, whatever was typed.
    let folder = std::path::absolute(folder)?.components().collect::<PathBuf>();
    match fs::read_dir(&folder) {
        Ok(_) => Ok(folder),
        Err(error) => Err(match error.kind() {
            ErrorKind::NotFound => unfit(&folder, "missing", NO_FOLDER.into()),
            ErrorKind::NotADirectory => unfit(&folder, "not-a-folder", NO_FOLDER.into()),
            _ => unfit(&folder, "unreadable", NO_FOLDER.into()),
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

/// The folder a new conversation works in when nobody chose one: in the drafts, one of its own, which a person knows
/// again by its day and the first words of its `title`.
pub fn folder_of(project: &Project, title: &str) -> Result<String> {
    if project.kind != Some(ProjectKind::Drafts) {
        refuse_gone(project)?;
        return Ok(project.path.clone());
    }
    fs::create_dir_all(&project.path)?;
    let name = draft_name(title, Zoned::now().date());
    for count in 1.. {
        let name = if count == 1 { name.clone() } else { format!("{name} {count}") };
        let folder = Path::new(&project.path).join(name);
        match fs::create_dir(&folder) {
            Ok(()) => return Ok(folder.to_string_lossy().into()),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => refuse!("The folder of this draft cannot be made in {}: {error}.", project.path),
        }
    }
    unreachable!("some number is free")
}

/// Refuses to work in a project whose folder somebody deleted, moved or unplugged.
pub fn refuse_gone(Project { id, name, path, .. }: &Project) -> Result<()> {
    if !Path::new(path).is_dir() {
        refuse!(
            { "projectId": id, "path": path, "field": "projectId", "expected": "a project whose folder exists" },
            "The folder of {name} is not there any more: {path}. Put it back, or choose another project."
        );
    }
    Ok(())
}

/// The day first, so that they sort and that no title makes a name that Windows reserves, such as `CON`.
fn draft_name(title: &str, day: Date) -> String {
    let is_unsafe = |c: char| c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*');
    let words: Vec<_> =
        title.split(|c| is_unsafe(c) || c.is_whitespace()).filter(|word| !word.is_empty()).take(6).collect();
    let words: String = words.join(" ").chars().take(60).collect();
    format!("{day} {}", words.trim_end_matches(['.', ' '])).trim_end().into()
}
