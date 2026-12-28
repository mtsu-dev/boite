//! What the window keeps of what a machine said, for when that machine is away: files that nobody but its user reads.

use crate::disk;
use std::{
    io,
    path::Path,
    sync::{Mutex, PoisonError},
};

/// The name of the core in front among those of the other machines, where it can be away as they can. That of this
/// computer is not.
pub const OWN: Option<&str> = None;
/// Whether what is said in the conversations is kept too.
pub const TALKS: bool = false;

/// One at a time writes there.
static WRITES: Mutex<()> = Mutex::new(());

/// Nothing when there is no such file, which one that cannot be read is not.
pub async fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match disk::read(path) {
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
    disk::rename(new, path)
}

/// Does this while no other window is at the same file. A program has one window.
pub async fn alone<T>(_: &Path, job: impl Future<Output = T>) -> T {
    job.await
}

pub fn forget(path: &Path) {
    let _one = WRITES.lock().unwrap_or_else(PoisonError::into_inner);
    let _ = disk::remove_file(path);
}
