//! What a person allows for good in a conversation: the very same call again, or a tool in a whole folder. That is until
//! the conversation has another mode, which is another answer to what may run, is put away, or Boite closes.

use crate::{
    App,
    error::Result,
    store::{Db, Document, Tx},
};
use api::{
    ThreadId,
    permissions::Permission,
    threads::{PermissionMode, Thread},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Component, Path, PathBuf},
};

#[derive(Default, Serialize, Deserialize)]
struct Always {
    mode: PermissionMode,
    grants: Vec<Grant>,
}

impl Document for Always {
    const NAME: &'static str = "always";
    type Id = ThreadId;
}

#[derive(Serialize, Deserialize)]
pub enum Grant {
    Call(String),
    Folder { tool: String, folder: PathBuf },
}

impl Grant {
    /// What allowing this call for good allows: it alone, or its tool in the folder that its card offers.
    pub fn of(asked: &Permission, folder: Option<&str>) -> Self {
        match folder {
            Some(folder) => Self::Folder { tool: asked.tool_name.clone(), folder: folder.into() },
            None => Self::Call(call(asked)),
        }
    }

    /// `path` is the file that the call reaches.
    pub fn covers(&self, asked: &Permission, path: Option<&Path>) -> bool {
        match self {
            Self::Call(known) => *known == call(asked),
            // The folder is the real one of that time: a link put in its place later leads out of it.
            Self::Folder { tool, folder } => {
                *tool == asked.tool_name && path.and_then(reached).is_some_and(|real| real.starts_with(folder))
            }
        }
    }
}

pub fn covers(db: &Db, thread: &Thread, asked: &Permission, path: Option<&Path>) -> Result<bool> {
    let Always { mode, grants } = Always::of(db, thread.id)?;
    Ok(mode == thread.permission_mode && grants.iter().any(|grant| grant.covers(asked, path)))
}

pub fn remember(tx: &mut Tx, thread: &Thread, grant: Grant) -> Result<()> {
    let mut always = Always::of(tx, thread.id)?;
    if always.mode != thread.permission_mode {
        always = Always { mode: thread.permission_mode, ..Always::default() };
    }
    always.grants.push(grant);
    always.put(tx, thread.id)
}

pub fn forget(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    Always::forget(tx, thread)
}

/// Boite was closed: whoever allowed something may not remember it.
pub fn start(app: &'static App) -> Result<()> {
    app.write(|tx| Always::ids(tx)?.into_iter().try_for_each(|thread| Always::forget(tx, thread)))
}

/// What a call reaches, by which it is known again: its description or the text of an edit may be another one.
fn call(asked: &Permission) -> String {
    let (tool, input) = (&asked.tool_name, &asked.input);
    let names = |name: &&str| match &input[*name] {
        Value::String(_) => true,
        Value::Array(words) => words.iter().all(Value::is_string),
        _ => false,
    };
    let targets = ["command", "cmd", "file_path", "filePath", "path"].into_iter().filter(names).collect::<Vec<_>>();
    if targets.is_empty() {
        return json!([tool, "input", input]).to_string();
    }
    let more = ["args", "cwd", "workdir"].into_iter().filter(|name| input.get(name).is_some());
    let reach = targets.into_iter().chain(more).map(|name| json!([name, input[name]]));
    json!([tool, reach.collect::<Vec<_>>()]).to_string()
}

/// The folder that a card offers for good: that of the file, or the one it names. Never a whole disk nor the home of
/// the person, which would allow the tool nearly everywhere.
pub fn offered(path: &Path) -> Option<String> {
    let real = reached(path)?;
    let folder = if real.is_dir() { real } else { real.parent()?.to_path_buf() };
    let is_home = || env::home_dir().and_then(|home| reached(&home)).is_some_and(|home| home == folder);
    (folder.parent().is_some() && !is_home()).then(|| folder.to_string_lossy().into_owned())
}

/// Where a path leads through its links, its last names being perhaps still to be made. `None` where that is not sure:
/// programs disagree on `link/..`, and a link that leads nowhere may lead somewhere later.
fn reached(path: &Path) -> Option<PathBuf> {
    let mut existing = PathBuf::new();
    for part in path.components() {
        if part != Component::ParentDir {
            existing.push(part);
        } else if fs::symlink_metadata(&existing).is_ok_and(|entry| entry.is_dir()) {
            existing.pop();
        } else {
            return None;
        }
    }
    let mut missing = vec![];
    loop {
        if let Ok(real) = existing.canonicalize() {
            return Some(missing.into_iter().rev().fold(usual(real), |path, name| path.join(name)));
        }
        if fs::symlink_metadata(&existing).is_ok() {
            return None;
        }
        missing.push(existing.file_name()?.to_os_string());
        existing.pop();
    }
}

/// Windows gives the real path of `C:\notes` as `\\?\C:\notes`, which a person would not know again.
fn usual(real: PathBuf) -> PathBuf {
    let plain = real.to_str().and_then(|path| path.strip_prefix(r"\\?\")).filter(|path| !path.starts_with("UNC"));
    plain.map_or_else(|| real.clone(), PathBuf::from)
}
