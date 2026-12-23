//! Files the core writes for others to read.

use std::{
    fs,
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
    let mut file = host::private_file(&part)?;
    file.set_len(0)?;
    file.write_all(content)?;
    drop(file);
    fs::rename(part, path)
}

fn part(path: &Path) -> PathBuf {
    path.with_file_name(format!(".{}.part", path.file_name().unwrap_or_default().to_string_lossy()))
}
