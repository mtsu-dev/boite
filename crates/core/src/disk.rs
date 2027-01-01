//! Files the core writes for others to read, and what a path is known by.

use std::{
    fs::{self, File, Metadata, Permissions},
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
    let mut file = host::private_file(&part)?;
    file.set_len(0)?;
    file.write_all(content)?;
    drop(file);
    fs::rename(part, path)
}

/// Whether a write that was cut left this file, ours or one of the core before this one.
pub fn is_part(name: &str) -> bool {
    let Some((before, end)) = name.strip_prefix('.').and_then(|name| name.rsplit_once('.')) else { return false };
    let is_random =
        |(_, random): (&str, &str)| random.len() == 24 && random.bytes().all(|byte| byte.is_ascii_hexdigit());
    end == "part" || (end == "tmp" && before.rsplit_once('.').is_some_and(is_random))
}

/// The same for a file that may be there: whoever could read it still can, and nobody else.
pub fn write_like(path: &Path, content: &[u8]) -> io::Result<()> {
    let rights = fs::metadata(path).map(|now| now.permissions());
    fs::create_dir_all(path.parent().unwrap_or(path))?;
    write_private(path, content)?;
    rights.map_or(Ok(()), |rights| fs::set_permissions(path, rights))
}

/// Writes the files that a process starts with, unless they are there. One that holds a secret is for this user alone.
pub fn write_all(files: &[(String, String)], secret: impl Fn(&str) -> Option<String>) -> io::Result<()> {
    for (path, text) in files {
        let path = Path::new(path);
        fs::create_dir_all(path.parent().unwrap_or(path))?;
        match secret(text) {
            Some(text) => write_private(path, text.as_bytes())?,
            None if fs::read_to_string(path).is_ok_and(|known| known == *text) => {}
            None => write_whole(path, text)?,
        }
    }
    Ok(())
}

/// Who may read and write a file. Git writes one anew without them: it only knows who may run it.
pub struct Rights(Option<Permissions>);

impl Rights {
    pub fn of(path: &Path) -> Self {
        Self(fs::symlink_metadata(path).ok().filter(Metadata::is_file).map(|found| found.permissions()))
    }

    /// Gives them to the file that is there now. Whether it can be run is its own.
    pub fn give(self, path: &Path) -> io::Result<()> {
        match (self.0, Self::of(path).0) {
            (Some(before), Some(now)) => fs::set_permissions(path, but_run_as(before, &now)),
            _ => Ok(()),
        }
    }
}

#[cfg(unix)]
fn but_run_as(before: Permissions, now: &Permissions) -> Permissions {
    use std::os::unix::fs::PermissionsExt;
    let before = before.mode();
    let runs = if now.mode() & 0o100 == 0 { 0 } else { (before & 0o444) >> 2 };
    Permissions::from_mode(before & 0o666 | runs)
}

#[cfg(not(unix))]
fn but_run_as(before: Permissions, _: &Permissions) -> Permissions {
    before
}

/// Moves a file or a link, also to another disk.
pub fn carry(from: &Path, to: &Path) -> io::Result<()> {
    match fs::rename(from, to) {
        Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
            let found = fs::symlink_metadata(from)?;
            if found.is_symlink() {
                host::link_file(&fs::read_link(from)?, to)?;
            } else if found.is_file() {
                fs::copy(from, to)?;
                File::open(to)?.set_modified(found.modified()?)?;
            } else {
                return Err(error);
            }
            fs::remove_file(from)
        }
        moved => moved,
    }
}

fn part(path: &Path) -> PathBuf {
    path.with_file_name(format!(".{}.part", path.file_name().unwrap_or_default().to_string_lossy()))
}

/// What all the spellings of a path have in common, for a disk that does not tell small letters from capitals.
pub fn key(path: &str) -> String {
    if cfg!(windows) { path.to_lowercase() } else { path.into() }
}

/// Copies a folder with all that is below. A link stays one, and leads where it led.
pub fn copy_folder(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (kind, from, to) = (entry.file_type()?, entry.path(), to.join(entry.file_name()));
        if kind.is_symlink() {
            let there = fs::read_link(&from)?;
            if from.is_dir() { host::link_folder(&there, &to)? } else { host::link_file(&there, &to)? }
        } else if kind.is_dir() {
            copy_folder(&from, &to)?;
        } else if kind.is_file() {
            fs::copy(from, to)?;
        }
    }
    fs::set_permissions(to, fs::metadata(from)?.permissions())
}
