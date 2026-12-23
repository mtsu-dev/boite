//! A mochi whose Boite, on one side, is older than the folders that move whole: its memory and its rules go as text in
//! the question itself, and nothing else of it can.

use super::{
    brain::{self, Manifest, PLAIN, Packed},
    parcel::{Parcel, Tree},
};
use crate::error::{Error, Result, refuse};
use serde_json::Value;
use std::{fs, path::Path};

/// Makes a parcel one that such a Boite reads.
pub fn fold(parcel: &mut Parcel, packed: &Packed) -> Result<()> {
    for (path, _, sha) in &packed.manifest.files {
        let Some(text) = packed.blobs.get(sha).and_then(|bytes| str::from_utf8(bytes).ok()) else {
            refuse!("{path} is not text, and the machine it goes to takes nothing else; update Boite there");
        };
        parcel.brain.insert(path.clone(), text.into());
    }
    (parcel.v, parcel.tree, parcel.left) = (1, None, None);
    Ok(())
}

/// Reads the parcel of such a Boite as one of today: its files wait in `folder` like those that came ahead.
pub fn unfold(parcel: &mut Parcel, folder: &Path) -> Result<()> {
    let mut files = vec![];
    fs::create_dir_all(folder)?;
    for (path, text) in std::mem::take(&mut parcel.brain) {
        let Value::String(text) = text else {
            return Err(Error::Invalid(format!("bot.move.brain.{path}: expected text")));
        };
        if !PLAIN.contains(&&*path) {
            return Err(Error::Invalid(format!("bot.move.brain.{path}: expected {}", PLAIN.join(", "))));
        }
        let sha = brain::print(text.as_bytes());
        fs::write(folder.join(&sha), &text)?;
        files.push((path, text.len() as u64, sha));
    }
    let list = Manifest::of(files);
    let bytes = serde_json::to_vec(&list)?;
    let manifest = brain::print(&bytes);
    fs::write(folder.join(&manifest), bytes)?;
    parcel.tree = Some(Tree { manifest, files: list.files.len(), bytes: list.bytes() });
    parcel.v = 2;
    Ok(())
}
