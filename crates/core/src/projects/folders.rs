//! The folders of the projects on the disk: what one is, where the drafts are, and those a person looks through to add
//! one.

use super::edit;
use crate::{
    App,
    disk::key,
    error::{Error, Result, log, refuse},
    files,
    router::Ctx,
};
use api::{
    ProjectId,
    projects::{Browsed, Folder, Looked, Project, ProjectKind},
};
use host::task::spawn_blocking;
use jiff::{Zoned, civil::Date};
use parking_lot::Mutex;
use serde_json::json;
use std::{
    collections::HashSet,
    env, fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, atomic::AtomicBool, mpsc},
    time::Duration,
};

/// How long somebody waits for the disk of a project, and for those of all of them, whose list is the first thing a
/// client asks. Whatever one says later is told then.
const PATIENCE: Duration = Duration::from_secs(2);
const GLANCE: Duration = Duration::from_millis(100);
/// How many folders are looked at together: one on a share whose machine is away does not hold the others.
const TOGETHER: usize = 6;

/// What is known of the disks of the projects while the core runs.
#[derive(Default)]
pub struct Disks {
    /// The folders whose disk has not answered in time. Nobody waits for it again until it does.
    stuck: Mutex<HashSet<PathBuf>>,
    /// Whether the projects with no icon were looked at.
    pub(super) swept: AtomicBool,
    /// Those that hold too much to [copy](crate::checkpoints) before every prompt.
    pub(crate) heavy: Mutex<HashSet<PathBuf>>,
}

/// Why a folder cannot be a project, in a form a client explains by itself.
pub(super) fn unfit(path: &Path, reason: &str, why: String) -> Error {
    let data = json!({ "field": "path", "path": path, "reason": reason, "expected": "a readable folder" });
    Error::Because(why, data)
}

fn reason(error: &io::Error) -> &'static str {
    match error.kind() {
        ErrorKind::NotFound => "missing",
        ErrorKind::NotADirectory => "not-a-folder",
        _ => "unreadable",
    }
}

/// Without `..` or a slash at the end, whatever was typed.
pub fn plain(path: &Path) -> Result<PathBuf> {
    Ok(files::plain(&std::path::absolute(path)?))
}

/// The folder that a path leads to, once it is there.
pub fn folder(path: &str, may_have: impl Fn(&Path) -> Result<()>) -> Result<PathBuf> {
    let path = path.trim();
    if !Path::new(path).is_absolute() || path.len() > 4096 {
        const EXPECTED: &str = "an absolute path to an existing directory on this machine";
        let mut data = json!({ "field": "path", "expected": EXPECTED });
        if !path.is_empty() && path.len() <= 4096 {
            (data["path"], data["reason"]) = (path.into(), "relative".into());
        }
        let got = if path.is_empty() { String::new() } else { format!(", got {}", path.get(..200).unwrap_or(path)) };
        return Err(Error::Because(format!("projects.add.path must be {EXPECTED}{got}"), data));
    }
    let folder = plain(Path::new(path))?;
    may_have(&folder)?;
    let reason = match fs::metadata(&folder) {
        Ok(found) if found.is_dir() => return Ok(if cfg!(target_os = "macos") { on_disk(&folder) } else { folder }),
        Ok(_) => "not-a-folder",
        Err(error) if error.kind() == ErrorKind::NotADirectory => "missing",
        Err(error) => reason(&error),
    };
    Err(unfit(&folder, reason, "a project path must be an existing directory".into()))
}

/// A folder as its disk spells it, for one that opens `photos` when `Photos` is there: two spellings are one project.
/// A link keeps its own name, and not the one of what it leads to.
pub(super) fn on_disk(folder: &Path) -> PathBuf {
    folder.components().fold(PathBuf::new(), |above, part| {
        let path = above.join(part);
        let real = if path.is_symlink() { None } else { host::real(&path).ok() };
        real.and_then(|real| real.file_name().map(|name| above.join(name))).unwrap_or(path)
    })
}

/// What the disk says is there. It gives no clear answer while it sleeps, and then what was known stands.
fn there(path: &Path) -> Option<Option<fs::Metadata>> {
    match fs::metadata(path) {
        Ok(found) => Some(Some(found)),
        Err(error) => matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory).then_some(None),
    }
}

pub(super) fn look(folder: &Path, known: Looked) -> Looked {
    let marker = there(&folder.join(".git"));
    if let Some(Some(_)) = marker {
        return Looked { repository: true, missing: None };
    }
    // A file in its place is no folder.
    let is_folder = there(folder).map(|found| found.is_some_and(|found| found.is_dir()));
    let missing = is_folder.map_or(known.missing == Some(true), |is_folder| !is_folder);
    let repository = known.repository && marker.is_none() && !missing;
    Looked { repository, missing: missing.then_some(true) }
}

/// Looks at the folder of a project, and tells the clients when it is not as it was.
pub(super) fn look_again(app: &'static App, id: ProjectId) -> Result<Looked> {
    let known = app.read(|view| view.get::<Project>(id))?;
    let before = Looked { repository: known.repository, missing: known.missing };
    let looked = look(Path::new(&known.path), before);
    if looked != before {
        app.write(|tx| {
            edit(tx, id, |project| (project.repository, project.missing) = (looked.repository, looked.missing))
        })?;
    }
    Ok(looked)
}

/// Looks at the folder of this project, or of all of them, and waits until each disk has answered or had its time.
pub fn look_at(app: &'static App, one: Option<ProjectId>) -> Result<()> {
    let projects = app.read(|view| view.rows::<Project>("WHERE ?1 IS NULL OR id = ?1", [one]))?;
    let stuck = app.disks.stuck.lock().clone();
    let left: Vec<_> = projects.into_iter().map(|project| (project.id, PathBuf::from(project.path))).collect();
    let left: Vec<_> = left.into_iter().filter(|(_, path)| !stuck.contains(path)).collect();
    let waits: HashSet<_> = left.iter().map(|(_, path)| path.clone()).collect();
    let waits = Arc::new(Mutex::new(waits));
    let left = Arc::new(Mutex::new(left));
    let (at_work, over) = mpsc::channel::<()>();
    for _ in 0..TOGETHER.min(left.lock().len()) {
        let (left, waits, at_work) = (left.clone(), waits.clone(), at_work.clone());
        spawn_blocking(move || {
            let _at_work = at_work;
            while let Some((id, path)) = { left.lock().pop() } {
                if let Err(Error::Internal(error)) = look_again(app, id) {
                    log!("{}: {error:?}", path.display());
                }
                waits.lock().remove(&path);
                app.disks.stuck.lock().remove(&path);
            }
        });
    }
    drop(at_work);
    if over.recv_timeout(one.map_or(GLANCE, |_| PATIENCE)).is_err_and(|ended| ended == mpsc::RecvTimeoutError::Timeout)
    {
        let waits = waits.lock();
        app.disks.stuck.lock().extend(waits.iter().cloned());
    }
    Ok(())
}

/// Refuses to work in a project whose folder somebody deleted, moved or unplugged.
fn refuse_gone(project: &Project, missing: bool) -> Result<()> {
    if missing && project.kind != Some(ProjectKind::Drafts) {
        refuse!(
            {
                "field": "projectId", "projectId": project.id, "project": project.name, "path": project.path,
                "expected": "an existing folder"
            },
            "the folder {} does not exist any more: it was deleted, moved or renamed", project.path
        );
    }
    Ok(())
}

/// The same after a look at the disk, and every client knows what it said.
pub(super) fn look_for(app: &'static App, project: &Project) -> Result<()> {
    refuse_gone(project, look_again(app, project.id)?.missing == Some(true))
}

pub async fn there_is(app: &'static App, project: &Project) -> Result<()> {
    let project = project.clone();
    spawn_blocking(move || look_for(app, &project)).await?
}

pub(super) fn browse(ctx: Ctx, path: Option<String>) -> Result<Browsed> {
    let home = || env::home_dir().unwrap_or_else(|| "/".into());
    let folder = path.map_or_else(home, PathBuf::from);
    if !folder.is_absolute() {
        refuse!(
            { "field": "path", "path": folder, "reason": "relative", "expected": "an absolute path" },
            "projects.browse.path must be an absolute directory path"
        );
    }
    let folder = plain(&folder)?;
    let names = files::Names::of(ctx, &folder)?;
    names.may_browse(&folder)?;
    let entries = fs::read_dir(&folder).map_err(|error| {
        let why = format!("projects.browse.path: cannot read directory \"{}\": {error}", folder.display());
        unfit(&folder, reason(&error), why)
    })?;
    let mut directories: Vec<_> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter(|entry| names.may_browse(&entry.path()).is_ok())
        .map(|entry| Folder {
            name: entry.file_name().to_string_lossy().into(),
            path: entry.path().to_string_lossy().into(),
        })
        .collect();
    // Those a program hides fill a home folder: they come after the ones a person named.
    directories.sort_by_cached_key(|Folder { name, .. }| (name.starts_with('.'), name.to_lowercase(), name.clone()));
    let parent = folder.parent().map(|parent| parent.to_string_lossy().into());
    Ok(Browsed { path: folder.to_string_lossy().into(), parent, directories })
}

/// Windows takes milliseconds to say it, and every row of a project asks.
static DOCUMENTS: LazyLock<Option<PathBuf>> =
    LazyLock::new(|| host::documents().or_else(|| Some(env::home_dir()?.join("Documents"))));

pub(super) fn drafts_folder() -> Option<PathBuf> {
    let chosen = env::var_os("BOITE_DRAFTS_DIR").filter(|chosen| !chosen.is_empty()).map(PathBuf::from);
    let folder = chosen.or_else(|| Some(DOCUMENTS.as_ref()?.join("Boite")))?;
    plain(&folder).ok()
}

/// What the project of a folder is, when it is not like the others.
pub fn kind(path: &str) -> Option<ProjectKind> {
    drafts_folder().is_some_and(|folder| key(&folder.to_string_lossy()) == key(path)).then_some(ProjectKind::Drafts)
}

/// The folder a new conversation works in when nobody chose one: in the drafts, one of its own, which a person knows
/// again by its day and the first words of its `title`.
pub fn folder_of(project: &Project, title: &str) -> Result<String> {
    if project.kind != Some(ProjectKind::Drafts) {
        refuse_gone(project, !Path::new(&project.path).is_dir())?;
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
            Err(error) => refuse!(
                { "says": "draft-folder", "folder": project.path, "error": error.to_string() },
                "The folder of this draft cannot be made in {}: {error}.",
                project.path
            ),
        }
    }
    unreachable!("some number is free")
}

/// The day first, so that they sort and that no title makes a name that Windows reserves, such as `CON`.
fn draft_name(title: &str, day: Date) -> String {
    let is_unsafe = |c: char| c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*');
    let words: Vec<_> =
        title.split(|c| is_unsafe(c) || c.is_whitespace()).filter(|word| !word.is_empty()).take(6).collect();
    let words: String = words.join(" ").chars().take(60).collect();
    format!("{day} {}", words.trim_end_matches(['.', ' '])).trim_end().into()
}
