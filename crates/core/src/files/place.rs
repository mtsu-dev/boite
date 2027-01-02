//! Where a path somebody gave leads: never out of the folder of the conversation, and to nothing that took the place of
//! what was looked at.

use crate::{
    App,
    error::{Error, Result, refuse},
};
use api::ThreadId;
use serde_json::json;
use std::{
    fs::{self, File, Metadata},
    io,
    path::{Component, Path, PathBuf},
};

const EXPECTED: &str = "an existing folder";

/// The folder a conversation works in, or why there is none.
pub async fn folder(app: &'static App, thread: ThreadId) -> Result<PathBuf> {
    let cwd = app.read(|view| view.one::<String>("SELECT data ->> 'cwd' FROM threads WHERE id = ?1", [thread]))?;
    let cwd = PathBuf::from(cwd.ok_or_else(|| Error::missing("conversation", thread))?);
    if tokio::fs::metadata(&cwd).await.is_ok_and(|found| found.is_dir()) {
        return Ok(cwd);
    }
    refuse!(
        { "reason": "cwd-gone", "field": "cwd", "threadId": thread, "cwd": cwd, "path": cwd, "expected": EXPECTED },
        "the folder {} does not exist any more: it was deleted, moved or renamed", cwd.display()
    );
}

/// Why a turn cannot start in a folder.
pub fn gone(thread: ThreadId, cwd: &Path) -> Error {
    let why = "this thread works in does not exist any more: its worktree was removed or the folder moved";
    let data = json!({ "reason": "cwd-gone", "field": "cwd", "threadId": thread, "cwd": cwd, "expected": EXPECTED });
    Error::Because(format!("the folder {} {why}", cwd.display()), data)
}

/// A path somebody gave, and what a refusal calls it.
#[derive(Clone, Copy)]
pub struct Asked<'a> {
    pub what: &'a str,
    pub path: &'a str,
}

impl<'a> From<&'a str> for Asked<'a> {
    fn from(path: &'a str) -> Self {
        Self { what: "path", path }
    }
}

impl<'a> From<&'a String> for Asked<'a> {
    fn from(path: &'a String) -> Self {
        Self::from(path.as_str())
    }
}

impl<'a> From<(&'a str, &'a str)> for Asked<'a> {
    fn from((what, path): (&'a str, &'a str)) -> Self {
        Self { what, path }
    }
}

impl<'a> From<(&'a str, &'a String)> for Asked<'a> {
    fn from((what, path): (&'a str, &'a String)) -> Self {
        Self { what, path }
    }
}

impl Asked<'_> {
    /// `files.read path is not a file: src`
    pub fn refused(self, why: &str) -> Error {
        let Self { what, path } = self;
        Error::Because(format!("{what} {why}: {path}"), json!({ "what": what, "path": path }))
    }

    fn leaves(self) -> Error {
        self.refused("leaves the thread's working directory")
    }

    /// Why something that was there a moment ago cannot be opened.
    fn unopened(self, error: &io::Error, writing: bool) -> Error {
        if error.kind() == io::ErrorKind::PermissionDenied {
            return self.refused(if writing {
                "cannot be written by this user"
            } else {
                "cannot be read by this user"
            });
        }
        self.refused("changed while it was opened")
    }
}

pub struct Found {
    pub absolute: PathBuf,
    /// From the folder, with `/`. Empty for the folder itself.
    pub relative: String,
    /// What it was when it was looked at.
    identity: Option<[u64; 2]>,
}

impl Found {
    /// Opens the very file that was looked at.
    pub fn open<'a>(&self, asked: impl Into<Asked<'a>>, writing: bool) -> Result<File> {
        let asked = asked.into();
        let file = host::open_file(&self.absolute, writing).map_err(|error| asked.unopened(&error, writing))?;
        if self.identity.is_none() || host::identity_of(&file).ok() != self.identity {
            return Err(asked.refused("changed while it was opened"));
        }
        Ok(file)
    }

    /// Makes a file in the very folder that was looked at.
    pub fn make<'a>(&self, asked: impl Into<Asked<'a>>, name: &str) -> Result<File> {
        let made = host::new_file(&self.absolute, self.identity.unwrap_or_default(), name);
        made.map_err(|error| asked.into().unopened(&error, true))
    }
}

/// Where a path of a client leads, whether something is there or not. Links on the way must stay inside too.
pub fn inside<'a>(cwd: &Path, asked: impl Into<Asked<'a>>) -> Result<Found> {
    let asked = asked.into();
    let path = plain(&cwd.join(asked.path));
    // A program that runs in the folder may know it by where its links lead.
    let real = real(cwd);
    let Some(rest) = below(&plain(cwd), &path).or_else(|| below(&real, &path)) else { return Err(asked.leaves()) };
    let absolute = if asked.path.contains(ODD) { as_named(cwd, &rest) } else { cwd.join(&rest) };
    let leads = absolute.parent().filter(|_| !rest.as_os_str().is_empty()).map(landing);
    if asked.path.contains('\0') || leads.is_some_and(|leads| !leads.is_some_and(|leads| leads.starts_with(&real))) {
        return Err(asked.leaves());
    }
    let relative = rest.iter().map(|part| part.to_string_lossy()).collect::<Vec<_>>().join("/");
    Ok(Found { absolute, relative, identity: None })
}

/// What is shown in the place of bytes that are no letter.
pub const ODD: char = char::REPLACEMENT_CHARACTER;

/// Where a path leads whose names were shown as well as they could be: one that is not UTF-8 is known by how it was
/// shown, when a single file of its folder is shown like that.
fn as_named(cwd: &Path, rest: &Path) -> PathBuf {
    rest.iter().fold(cwd.into(), |folder: PathBuf, part| {
        let (there, shown) = (folder.join(part), part.to_string_lossy());
        if !shown.contains(ODD) || there.symlink_metadata().is_ok() {
            return there;
        }
        let names = fs::read_dir(&folder).into_iter().flatten().flatten().map(|entry| entry.file_name());
        let mut same = names.filter(|name| name.to_string_lossy() == shown);
        if let (Some(name), None) = (same.next(), same.next()) { folder.join(name) } else { there }
    })
}

/// The same for a name of the past, by how it is written: where a link leads by now says nothing of it.
pub fn written<'a>(cwd: &Path, asked: impl Into<Asked<'a>>) -> Result<String> {
    let asked = asked.into();
    let rest = below(&plain(cwd), &plain(&cwd.join(asked.path))).filter(|_| !asked.path.contains('\0'));
    let rest = rest.ok_or_else(|| asked.leaves())?;
    Ok(rest.iter().map(|part| part.to_string_lossy()).collect::<Vec<_>>().join("/"))
}

/// The same for something that has to be there: a link is followed, and may not lead out.
pub fn existing<'a>(cwd: &Path, asked: impl Into<Asked<'a>>) -> Result<(Found, Metadata)> {
    let asked = asked.into();
    let found = inside(cwd, asked)?;
    let look = || {
        let absolute = host::real(&found.absolute)?;
        Ok::<_, io::Error>((host::identity(&absolute)?, fs::metadata(&absolute)?, absolute))
    };
    let Ok((identity, metadata, absolute)) = look() else { return Err(asked.refused("does not exist")) };
    if !absolute.starts_with(real(cwd)) {
        return Err(asked.leaves());
    }
    Ok((Found { absolute, relative: found.relative, identity: Some(identity) }, metadata))
}

/// The same for a file.
pub fn a_file<'a>(cwd: &Path, asked: impl Into<Asked<'a>>) -> Result<(Found, Metadata)> {
    let asked = asked.into();
    let found = existing(cwd, asked)?;
    if found.1.is_file() { Ok(found) } else { Err(asked.refused("is not a file")) }
}

/// The same for a folder.
pub fn a_folder<'a>(cwd: &Path, asked: impl Into<Asked<'a>>) -> Result<(Found, Metadata)> {
    let asked = asked.into();
    let found = existing(cwd, asked)?;
    if found.1.is_dir() { Ok(found) } else { Err(asked.refused("is not a directory")) }
}

/// Whether a file that an agent writes is one of the folder, wherever the links of its path lead. A link to nothing leads
/// nobody knows where, and the folder itself is no file.
pub fn takes(cwd: &Path, path: &str) -> bool {
    let is_new = |found: &Found| found.absolute.symlink_metadata().is_err();
    inside(cwd, path).is_ok_and(|found| !found.relative.is_empty() && (is_new(&found) || existing(cwd, path).is_ok()))
}

/// Where a path leads, or the path itself when that cannot be told.
pub fn real(path: &Path) -> PathBuf {
    host::real(path).unwrap_or_else(|_| path.into())
}

/// Where a path lies once the links on its way are followed, whether something is there or not. Nothing for one that
/// goes through a link to nothing, or where nobody may look.
pub fn landing(path: &Path) -> Option<PathBuf> {
    for folder in path.ancestors() {
        match host::real(folder) {
            Ok(real) => return Some(real.join(path.strip_prefix(folder).ok()?)),
            Err(error) if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => {
                if folder.symlink_metadata().is_ok() {
                    return None;
                }
            }
            Err(_) => return None,
        }
    }
    None
}

/// A path without `.` and `..`, read as it is written.
pub fn plain(path: &Path) -> PathBuf {
    path.components().fold(PathBuf::new(), |mut plain, part| {
        match part {
            Component::CurDir => {}
            Component::ParentDir => drop(plain.pop()),
            part => plain.push(part),
        }
        plain
    })
}

/// The rest of a path that is in a folder. Windows does not tell small letters from capitals.
fn below(folder: &Path, path: &Path) -> Option<PathBuf> {
    let mut rest = path.components();
    let is = |a: Component, b: Component| a == b || cfg!(windows) && a.as_os_str().eq_ignore_ascii_case(b.as_os_str());
    folder.components().all(|part| rest.next().is_some_and(|next| is(part, next))).then(|| rest.as_path().into())
}

/// Refuses what no path of a message can be.
pub fn refuse_unreadable(what: &str, path: &str) -> Result<()> {
    if path.is_empty() || path.contains(|letter: char| letter < ' ') {
        refuse!({ "path": path }, "{what}: expected a file path, got {}", json!(path));
    }
    Ok(())
}
