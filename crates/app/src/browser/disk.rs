//! What a page keeps of its own, in the storage that its browser has for it. A path is a name there, and a folder none.

use crate::browser::storage;
use std::{
    io::{Error, ErrorKind, Result},
    path::Path,
};
use web_sys::Storage;

fn there() -> Result<Storage> {
    storage().ok_or_else(|| ErrorKind::Unsupported.into())
}

fn name(path: &Path) -> String {
    format!("boite.window/{}", path.display())
}

pub fn read(path: impl AsRef<Path>) -> Result<Vec<u8>> {
    let found = there()?.get_item(&name(path.as_ref())).ok().flatten();
    found.map(String::into_bytes).ok_or_else(|| ErrorKind::NotFound.into())
}

/// Only text: all that is kept is JSON.
pub fn write(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> Result<()> {
    let text = str::from_utf8(bytes.as_ref()).map_err(|_| ErrorKind::InvalidData)?;
    there()?.set_item(&name(path.as_ref()), text).map_err(|_| Error::from(ErrorKind::QuotaExceeded))
}

pub fn remove_file(path: impl AsRef<Path>) -> Result<()> {
    there()?.remove_item(&name(path.as_ref())).map_err(|_| ErrorKind::Other.into())
}

pub fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> Result<()> {
    write(to, read(&from)?)?;
    remove_file(from)
}

pub fn create_dir_all(_: impl AsRef<Path>) -> Result<()> {
    there().map(drop)
}

/// All that a folder would have.
pub fn remove_dir_all(path: impl AsRef<Path>) -> Result<()> {
    let (storage, folder) = (there()?, format!("{}/", name(path.as_ref())));
    let names = (0..storage.length().unwrap_or_default()).filter_map(|nth| storage.key(nth).ok()?);
    let names: Vec<String> = names.filter(|name| name.starts_with(&folder)).collect();
    names.iter().for_each(|name| drop(storage.remove_item(name)));
    Ok(())
}

pub fn write_own(path: &Path, bytes: &[u8]) -> Result<()> {
    write(path, bytes)
}
