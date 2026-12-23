//! Files the core writes for others to read.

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

/// The same in a folder that is there, for what the next start depends on: a power cut right after leaves it whole.
pub fn write_lasting(path: &Path, content: &[u8]) -> io::Result<()> {
    let part = part(path);
    let mut file = File::create(&part)?;
    file.write_all(content)?;
    file.sync_all()?;
    fs::rename(part, path)?;
    // Its name is written with the folder.
    #[cfg(unix)]
    File::open(path.parent().unwrap_or(path))?.sync_all()?;
    Ok(())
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
