//! Files the core writes for others to read, and what a path is known by.

use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

/// Writes a file, and the folders above it. Whoever reads it meanwhile finds what was there before.
pub fn write_whole(path: &Path, text: impl AsRef<[u8]>) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap_or(path))?;
    let part = part(path);
    fs::write(&part, text)?;
    fs::rename(part, path)
}

/// The same in a folder that is there, for a file that only this user can read.
pub fn write_private(path: &Path, content: &[u8]) -> io::Result<()> {
    let part = part(path);
    let mut options = File::options();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&part)?.write_all(content)?;
    fs::rename(part, path)
}

fn part(path: &Path) -> PathBuf {
    path.with_file_name(format!(".{}.part", path.file_name().unwrap_or_default().to_string_lossy()))
}

/// What all the spellings of a path have in common, for a disk that does not tell small letters from capitals.
pub fn key(path: &str) -> String {
    if cfg!(windows) { path.to_lowercase() } else { path.into() }
}
