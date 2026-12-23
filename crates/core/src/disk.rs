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

/// Whether a write that was cut left this file, ours or one of the core before this one.
pub fn is_part(name: &str) -> bool {
    let Some((before, end)) = name.strip_prefix('.').and_then(|name| name.rsplit_once('.')) else { return false };
    let is_random =
        |(_, random): (&str, &str)| random.len() == 24 && random.bytes().all(|byte| byte.is_ascii_hexdigit());
    end == "part" || (end == "tmp" && before.rsplit_once('.').is_some_and(is_random))
}

fn part(path: &Path) -> PathBuf {
    path.with_file_name(format!(".{}.part", path.file_name().unwrap_or_default().to_string_lossy()))
}
