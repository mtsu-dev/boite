//! What the files of a mochi held at some moment, to put them back.
//!
//! A text is kept once under its hash, in a folder of the core, and [`Files`] in the journal say which file held it.

use super::{Mochi, folder};
use crate::{App, disk, error::Result, store::Tx, token::hash};
use api::MochiId;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

/// The hash of each file, by its path in the folder of its mochi.
pub type Files = BTreeMap<String, String>;

/// A longer one is no note.
const LONGEST: u64 = 256 * 1024;
/// `skills/<name>/SKILL.md`.
const DEPTH: usize = 3;

pub fn place(app: &App, mochi: MochiId) -> PathBuf {
    app.dir.join("mochi-copies").join(mochi.to_string())
}

/// Keeps a text, and says under which hash.
pub fn keep(app: &App, mochi: MochiId, text: &str) -> Result<String> {
    let hash = hash(text);
    let path = place(app, mochi).join(&hash);
    if !path.exists() {
        disk::write_whole(&path, text)?;
    }
    Ok(hash)
}

pub fn text(app: &App, mochi: MochiId, hash: &str) -> Result<String> {
    Ok(fs::read_to_string(place(app, mochi).join(hash))?)
}

/// Keeps every note of a mochi as it is now.
pub fn take(app: &App, mochi: &Mochi) -> Result<Files> {
    let notes = notes(&mochi.brain)?;
    notes.into_iter().map(|(name, text)| Ok((name, keep(app, mochi.profile.id, &text)?))).collect()
}

/// The notes of a folder, but for what its routines found, which only the core writes.
fn notes(brain: &Path) -> Result<Vec<(String, String)>> {
    let (mut found, mut folders) = (vec![], vec![(brain.to_path_buf(), String::new(), 1)]);
    while let Some((folder, above, depth)) = folders.pop() {
        for file in fs::read_dir(folder).into_iter().flatten().flatten() {
            let Ok(name) = file.file_name().into_string() else { continue };
            let (path, kind) = (format!("{above}{name}"), file.file_type()?);
            if kind.is_dir() && depth < DEPTH && path != super::runs::FOLDER && !name.starts_with('.') {
                folders.push((file.path(), format!("{path}/"), depth + 1));
            } else if kind.is_file() && name.ends_with(".md") && file.metadata()?.len() <= LONGEST {
                found.push((path, String::from_utf8_lossy(&fs::read(file.path())?).into_owned()));
            }
        }
    }
    Ok(found)
}

/// Gives the notes of a mochi what they held `before`, and names those that held something else. What they held is
/// kept too.
pub fn put_back(tx: &mut Tx, mochi: &Mochi, before: &Files) -> Result<Vec<String>> {
    let now = take(tx.app, mochi)?;
    let names: BTreeSet<_> =
        before.keys().chain(now.keys()).filter(|name| before.get(*name) != now.get(*name)).collect();
    for name in &names {
        let held = before.get(*name).map(|hash| text(tx.app, mochi.profile.id, hash)).transpose()?;
        restore(tx, mochi, name, held.as_deref())?;
    }
    Ok(names.into_iter().cloned().collect())
}

/// Gives a file a text, or takes it away.
pub fn restore(tx: &mut Tx, mochi: &Mochi, name: &str, text: Option<&str>) -> Result<()> {
    let Some(text) = text else {
        tx.mochis_changed();
        return Ok(fs::remove_file(mochi.brain.join(name))?);
    };
    folder::write(tx, mochi, name, text)
}

/// Takes away what is old and that no row of the journal refers to.
pub fn sweep(app: &App, mochi: MochiId, named: &BTreeSet<&String>) -> Result<()> {
    const KEPT: Duration = Duration::from_secs(14 * 24 * 60 * 60);
    for file in fs::read_dir(place(app, mochi)).into_iter().flatten().flatten() {
        let is_named = file.file_name().into_string().is_ok_and(|name| named.contains(&name));
        let age = file.metadata()?.modified()?.elapsed().unwrap_or_default();
        if !is_named && age > KEPT {
            fs::remove_file(file.path())?;
        }
    }
    Ok(())
}
