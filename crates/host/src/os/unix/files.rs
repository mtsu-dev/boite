//! The files of Linux and macOS.

use crate::machine::Disk;
use std::{
    ffi::OsStr,
    fs, io,
    os::unix::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    },
    path::{Path, PathBuf},
};

/// Where a path leads once each link is followed.
#[expect(clippy::disallowed_methods, reason = "this is what everything else goes through")]
pub fn real(path: impl AsRef<Path>) -> io::Result<PathBuf> {
    path.as_ref().canonicalize()
}

/// What tells a folder from another that takes its place.
pub fn identity(folder: &Path) -> io::Result<[u64; 2]> {
    fs::metadata(folder).map(|found| [found.dev(), found.ino()])
}

/// Whether a path still names this file.
pub fn is_at(file: &fs::File, path: &Path) -> bool {
    file.metadata().is_ok_and(|own| identity(path).is_ok_and(|there| there == [own.dev(), own.ino()]))
}

/// Whether an open file is the one at this path, and has no other name.
pub fn is_only_name(file: &fs::File, path: &Path) -> bool {
    let (Ok(open), Ok(named)) = (file.metadata(), fs::symlink_metadata(path)) else { return false };
    open.nlink() == 1 && (open.dev(), open.ino()) == (named.dev(), named.ino())
}

/// Makes this process the only one to have a file, until it closes it. Whether it could.
pub fn hold(file: &fs::File) -> bool {
    file.try_lock().is_ok()
}

/// A folder nobody but this user can look into.
pub fn private_folder(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

/// A file nobody but this user can read, there already or not. A link is refused, wherever it leads.
pub fn private_file(path: &Path) -> io::Result<fs::File> {
    let flags = rustix::fs::OFlags::NOFOLLOW.bits() as i32;
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(flags)
        .open(path)?;
    file.set_permissions(fs::Permissions::from_mode(0o600))?;
    Ok(file)
}

/// A folder that is another one, elsewhere.
pub fn link_folder(from: &Path, to: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(from, to)
}

/// A file that is another one, elsewhere.
pub fn link_file(from: &Path, to: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(from, to)
}

/// Two folders beside one another change places. On Linux nobody ever finds one missing.
pub fn trade(one: &Path, other: &Path) -> io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        if renameat_with(CWD, one, CWD, other, RenameFlags::EXCHANGE).is_ok() {
            return Ok(());
        }
    }
    // Some disks know no exchange.
    let aside = other.with_extension("aside");
    fs::rename(one, &aside)?;
    fs::rename(other, one).inspect_err(|_| drop(fs::rename(&aside, one)))?;
    fs::rename(aside, other)
}

/// Whether this user may put things into a folder.
pub fn can_write(folder: &Path) -> bool {
    rustix::fs::access(folder, rustix::fs::Access::WRITE_OK).is_ok()
}

/// Lets a file that Boite wrote be started.
pub fn make_program(path: &Path) -> io::Result<()> {
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
}

/// How many bytes this user can still write where `path` is, and how many that disk has.
pub fn room(path: &Path) -> Option<(u64, u64)> {
    let found = rustix::fs::statvfs(path).ok()?;
    Some((found.f_bavail * found.f_frsize, found.f_blocks * found.f_frsize))
}

/// A path as another program wrote it, whatever its bytes.
pub fn path_of(bytes: &[u8]) -> PathBuf {
    OsStr::from_bytes(bytes).into()
}

/// A path as paths are compared. Two that differ in their capitals may be two files here.
pub fn compared(path: &str) -> String {
    path.into()
}

/// Only on Windows does a process keep the folder it works in from being removed.
pub fn is_held(_error: &io::Error) -> bool {
    false
}

/// Gives this user back the right to look into every folder there and to empty it. A tool that was stopped before it
/// cleaned up can leave one that nobody may read.
pub fn open_up(folder: &Path) {
    let Ok(about) = fs::symlink_metadata(folder) else { return };
    if !about.is_dir() {
        return;
    }
    let _ = fs::set_permissions(folder, fs::Permissions::from_mode(about.permissions().mode() | 0o700));
    for inside in fs::read_dir(folder).into_iter().flatten().flatten() {
        open_up(&inside.path());
    }
}

/// How much room there is on what is mounted at this place.
pub fn disk(name: String) -> Option<Disk> {
    let found = rustix::fs::statvfs(&name).ok()?;
    let disk = Disk { total: found.f_blocks * found.f_frsize, free: found.f_bavail * found.f_frsize, name };
    (disk.total > 0).then_some(disk)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remove_folder;

    #[test]
    fn a_folder_nobody_may_read_goes_too() {
        let folder = std::env::temp_dir().join(format!("boite-closed-{}", std::process::id()));
        fs::create_dir_all(folder.join("inside/more")).unwrap();
        fs::set_permissions(folder.join("inside"), fs::Permissions::from_mode(0o000)).unwrap();
        remove_folder(&folder).unwrap();
        assert!(!folder.exists());
    }
}
