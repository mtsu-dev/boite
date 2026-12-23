//! Where a path somebody gave leads: never out of the folder of the conversation.

use crate::{
    App,
    error::{Error, Result, refuse},
};
use api::ThreadId;
use serde_json::json;
use std::{
    fs,
    fs::Metadata,
    io::ErrorKind,
    path::{Component, Path, PathBuf},
};

/// The folder a conversation works in, or why there is none.
pub async fn folder(app: &'static App, thread: ThreadId) -> Result<PathBuf> {
    let cwd = app.read(|view| view.one::<String>("SELECT data ->> 'cwd' FROM threads WHERE id = ?1", [thread]))?;
    let cwd = PathBuf::from(cwd.ok_or_else(|| Error::missing("conversation", thread))?);
    if tokio::fs::metadata(&cwd).await.is_ok_and(|found| found.is_dir()) {
        return Ok(cwd);
    }
    Err(gone(thread, &cwd))
}

pub fn gone(thread: ThreadId, cwd: &Path) -> Error {
    let why = format!(
        "the folder {} this thread works in does not exist any more: its worktree was removed or the folder moved",
        cwd.display()
    );
    let expected = "an existing folder";
    let data = json!({ "reason": "cwd-gone", "field": "cwd", "threadId": thread, "cwd": cwd, "expected": expected });
    Error::Because(why, data)
}

pub struct Found {
    pub absolute: PathBuf,
    /// From the folder, with `/`. Empty for the folder itself.
    pub relative: String,
}

/// `what` is what was given for it.
pub fn outside(what: &str, path: &str) -> Error {
    Error::Because(
        format!("{what} leaves the thread's working directory: {path}"),
        json!({ "what": what, "path": path }),
    )
}

/// Where a path of a client leads, whether something is there or not. Links on the way must stay inside too.
pub fn inside(cwd: &Path, path: &str) -> Result<Found> {
    let mut parts: Vec<PathBuf> = vec![];
    let asked = Path::new(path);
    // A program that runs in the folder may know it by where its links lead.
    let real = host::real(cwd).unwrap_or_default();
    let rest = asked.strip_prefix(cwd).or_else(|_| asked.strip_prefix(real)).unwrap_or(asked);
    for part in rest.components() {
        match part {
            Component::CurDir => {}
            Component::Normal(name) if !path.contains('\0') => parts.push(name.into()),
            Component::ParentDir if parts.pop().is_some() => {}
            _ => return Err(outside("the path", path)),
        }
    }
    let absolute = parts.iter().fold(cwd.to_path_buf(), |folder, part| folder.join(part));
    let real = absolute.ancestors().skip(1).find_map(|folder| host::real(folder).ok());
    if !parts.is_empty() && !real.is_some_and(|real| host::real(cwd).is_ok_and(|cwd| real.starts_with(cwd))) {
        return Err(outside("the path", path));
    }
    let relative = parts.iter().map(|part| part.to_string_lossy()).collect::<Vec<_>>().join("/");
    Ok(Found { absolute, relative })
}

/// The same for something that has to be there: a link is followed, and may not lead out.
pub fn existing(cwd: &Path, path: &str) -> Result<(Found, Metadata)> {
    let found = inside(cwd, path)?;
    let real = match host::real(&found.absolute) {
        Ok(real) => real,
        Err(error) if error.kind() == ErrorKind::PermissionDenied => refuse!("{path} cannot be read."),
        Err(_) => refuse!("There is no {path} in the folder of this conversation."),
    };
    if !real.starts_with(host::real(cwd)?) {
        return Err(outside("the path", path));
    }
    let metadata = fs::metadata(&real)?;
    Ok((Found { absolute: real, ..found }, metadata))
}

/// Whether a file that an agent writes is one of the folder, wherever the links of its path lead. A link to nothing leads
/// nobody knows where, and the folder itself is no file.
pub fn takes(cwd: &Path, path: &str) -> bool {
    let is_new = |found: &Found| found.absolute.symlink_metadata().is_err();
    inside(cwd, path).is_ok_and(|found| !found.relative.is_empty() && (is_new(&found) || existing(cwd, path).is_ok()))
}

/// Where a path leads, whether something is there or not.
pub fn real(path: &Path) -> PathBuf {
    for folder in path.ancestors() {
        if let Ok(real) = host::real(folder) {
            return path.strip_prefix(folder).map_or(real.clone(), |rest| real.join(rest));
        }
    }
    path.into()
}
