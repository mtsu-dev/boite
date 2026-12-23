//! Files the core writes for others to read.

use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{task::spawn_blocking, time::sleep};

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

/// The same for a file that may be there: whoever could read it still can, and nobody else.
pub fn write_like(path: &Path, content: &[u8]) -> io::Result<()> {
    let rights = fs::metadata(path).map(|now| now.permissions());
    fs::create_dir_all(path.parent().unwrap_or(path))?;
    write_private(path, content)?;
    rights.map_or(Ok(()), |rights| fs::set_permissions(path, rights))
}

/// Deletes a folder that a program which just ended may still hold for a moment, on some systems.
pub async fn delete_folder(folder: &Path) -> io::Result<()> {
    let mut tries = 0;
    loop {
        let folder = folder.to_path_buf();
        match spawn_blocking(move || fs::remove_dir_all(folder)).await? {
            Err(error) if error.kind() != io::ErrorKind::NotFound && tries < 20 => tries += 1,
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => return Ok(()),
        }
        sleep(Duration::from_millis(100)).await;
    }
}

fn part(path: &Path) -> PathBuf {
    path.with_file_name(format!(".{}.part", path.file_name().unwrap_or_default().to_string_lossy()))
}
