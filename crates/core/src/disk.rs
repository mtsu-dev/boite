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

/// Writes the files that a process starts with, unless they are there. One that holds a secret is for this user alone.
pub fn write_all(files: &[(String, String)], secret: impl Fn(&str) -> Option<String>) -> io::Result<()> {
    for (path, text) in files {
        let path = Path::new(path);
        match secret(text) {
            Some(text) => write_private(path, text.as_bytes())?,
            None if fs::read_to_string(path).is_ok_and(|known| known == *text) => {}
            None => write_whole(path, text)?,
        }
    }
    Ok(())
}

fn part(path: &Path) -> PathBuf {
    path.with_file_name(format!(".{}.part", path.file_name().unwrap_or_default().to_string_lossy()))
}
