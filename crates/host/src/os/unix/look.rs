//! Files as they are, never what a link leads to.

use crate::os::{Kind, Look};
use rustix::fs::OFlags;
use std::{
    fs::{self, File, Metadata},
    io,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

/// What is at a path.
pub fn look(path: &Path) -> io::Result<Look> {
    fs::symlink_metadata(path).map(|found| seen(&found))
}

/// What an open file is, whatever has its path by now.
pub fn look_at(file: &File) -> io::Result<Look> {
    file.metadata().map(|found| seen(&found))
}

fn seen(found: &Metadata) -> Look {
    let kind = match found.file_type() {
        kind if kind.is_file() => Kind::File,
        kind if kind.is_dir() => Kind::Folder,
        _ => Kind::Other,
    };
    let time = |seconds: i64, rest: i64| i128::from(seconds) * 1_000_000_000 + i128::from(rest);
    Look {
        kind,
        links: found.nlink(),
        id: [found.dev(), found.ino()],
        size: found.size(),
        written: time(found.mtime(), found.mtime_nsec()),
        changed: time(found.ctime(), found.ctime_nsec()),
        mode: found.mode() & 0o777,
    }
}

/// Opens a file that is there, unless it is a link. One that would wait for somebody does not.
pub fn open_itself(path: &Path, writes: bool) -> io::Result<File> {
    let flags = OFlags::NOFOLLOW | OFlags::NONBLOCK;
    File::options().read(true).write(writes).custom_flags(flags.bits() as i32).open(path)
}

/// Makes a file where there is nothing, not even a link. Its owner alone reads it.
pub fn make_file(path: &Path, look: &Look) -> io::Result<File> {
    File::options().write(true).create_new(true).mode(0o600 | look.mode & 0o111).open(path)
}
