//! What the window keeps of what a machine said, for when that machine is away: files that nobody but its user reads.

use crate::{disk, kept::patient};
use std::{
    io,
    path::Path,
    sync::{Mutex, PoisonError},
};

/// The name of the core in front among those of the other machines, where it can be away as they can. That of this
/// computer is not.
pub const OWN: Option<&str> = if cfg!(afar) { Some("home") } else { None };
/// Whether what is said in the conversations is kept too.
pub const TALKS: bool = cfg!(afar);
/// Whether those that nobody opened yet are kept as well: a phone leaves the network of its machine every day.
pub const AHEAD: bool = cfg!(target_os = "android");

/// One at a time writes there.
static WRITES: Mutex<()> = Mutex::new(());

/// Nothing when there is no such file, which one that cannot be read is not.
pub async fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match patient(|| disk::read(path)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        read => read.map(Some),
    }
}

/// All of it or nothing.
pub async fn write(path: &Path, bytes: Vec<u8>) -> io::Result<()> {
    let _one = WRITES.lock().unwrap_or_else(PoisonError::into_inner);
    path.parent().map_or(Ok(()), disk::create_dir_all)?;
    let new = path.with_extension("new.json");
    let _ = disk::remove_file(&new);
    disk::write_own(&new, &bytes)?;
    patient(|| disk::rename(&new, path))
}

/// No other window is at a file for as long as this is there.
pub struct Lock;

impl Lock {
    pub const fn is_held(&self) -> bool {
        true
    }
}

/// A program has one window.
pub async fn lock(_: &Path) -> Lock {
    Lock
}

/// What is in a folder, by name.
pub async fn names(folder: &Path) -> Vec<String> {
    let all = folder.read_dir().into_iter().flatten().flatten();
    all.map(|one| one.file_name().to_string_lossy().into_owned()).collect()
}

/// The same for one file, when it matters that it is no more there.
pub async fn remove(file: &Path) -> io::Result<()> {
    let _one = WRITES.lock().unwrap_or_else(PoisonError::into_inner);
    match patient(|| disk::remove_file(file)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// With all that is in it, for a folder.
pub fn forget(path: &Path) {
    let _one = WRITES.lock().unwrap_or_else(PoisonError::into_inner);
    let _ = if path.is_dir() { disk::remove_dir_all(path) } else { disk::remove_file(path) };
}
