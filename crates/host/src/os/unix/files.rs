//! Where files are, and files opened as they were looked at, whatever takes their place meanwhile.

use rustix::fs::{Mode, OFlags, openat};
use std::{
    fs::{File, OpenOptions},
    io,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

/// Opens a file, or fails: nothing that waits for a writer, and no link that stands in its place.
pub fn open_file(path: &Path, writing: bool) -> io::Result<File> {
    let flags = (OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32;
    OpenOptions::new().read(!writing).write(writing).custom_flags(flags).open(path)
}

/// What tells an open file from another that takes its place.
pub fn identity_of(file: &File) -> io::Result<[u64; 2]> {
    file.metadata().map(|found| [found.dev(), found.ino()])
}

/// Makes a file in a folder that is still the one with this identity, wherever its path leads by now.
pub fn new_file(folder: &Path, identity: [u64; 2], name: &str) -> io::Result<File> {
    let folder = open_file(folder, false)?;
    if identity_of(&folder)? != identity {
        return Err(io::Error::other("another folder took its place"));
    }
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    Ok(openat(&folder, name, flags, Mode::from_raw_mode(0o666))?.into())
}

/// Where a path leads once every link is followed.
pub fn canonical(path: &Path) -> io::Result<PathBuf> {
    path.canonicalize()
}

/// The program to start for `git`.
pub fn git() -> PathBuf {
    "git".into()
}
