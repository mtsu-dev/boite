//! The files of Linux and macOS, opened as they were looked at, whatever takes their place meanwhile.

use super::system;
use crate::machine::Disk;
use rustix::fs::{Mode, OFlags, openat};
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

/// Whether a git works in it, or in a folder inside it. What a person has open there does not count.
pub fn is_worked_in(folder: &Path) -> bool {
    real(folder).is_ok_and(|own| system::git_places().any(|there| there.starts_with(&own)))
}

/// Opens a file, or fails: nothing that waits for a writer, and no link that stands in its place.
pub fn open_file(path: &Path, writing: bool) -> io::Result<fs::File> {
    let flags = (OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32;
    fs::OpenOptions::new().read(!writing).write(writing).custom_flags(flags).open(path)
}

/// What tells an open file from another that takes its place.
pub fn identity_of(file: &fs::File) -> io::Result<[u64; 2]> {
    file.metadata().map(|found| [found.dev(), found.ino()])
}

/// Makes a file in a folder that is still the one with this identity, wherever its path leads by now.
pub fn new_file(folder: &Path, identity: [u64; 2], name: &str) -> io::Result<fs::File> {
    let folder = open_file(folder, false)?;
    if identity_of(&folder)? != identity {
        return Err(io::Error::other("another folder took its place"));
    }
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    Ok(openat(&folder, name, flags, Mode::from_raw_mode(0o666))?.into())
}

/// What tells a file from the same one after a change: a write moves its dates, and another file in its place has
/// another number.
pub fn stamp(path: &Path) -> Option<[i128; 4]> {
    let about = fs::metadata(path).ok()?;
    let moment = |seconds: i64, more: i64| i128::from(seconds) * 1_000_000_000 + i128::from(more);
    let (written, changed) = (moment(about.mtime(), about.mtime_nsec()), moment(about.ctime(), about.ctime_nsec()));
    Some([about.ino().into(), about.size().into(), written, changed])
}

/// Whether a path still names this file.
pub fn is_at(file: &fs::File, path: &Path) -> bool {
    identity_of(file).is_ok_and(|own| identity(path).is_ok_and(|there| there == own))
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
    let flags = OFlags::NOFOLLOW.bits() as i32;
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

/// Whether it is a file that nobody but this user can read or write.
pub fn is_private_file(path: &Path) -> io::Result<bool> {
    let about = fs::symlink_metadata(path)?;
    Ok(about.is_file() && about.permissions().mode() & 0o077 == 0)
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
    #[cfg(not(target_os = "macos"))]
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
    use std::{
        process::{Child, Stdio},
        thread::sleep,
        time::{Duration, Instant},
    };

    #[test]
    fn a_folder_nobody_may_read_goes_too() {
        let folder = std::env::temp_dir().join(format!("boite-closed-{}", std::process::id()));
        fs::create_dir_all(folder.join("inside/more")).unwrap();
        fs::set_permissions(folder.join("inside"), fs::Permissions::from_mode(0o000)).unwrap();
        remove_folder(&folder).unwrap();
        assert!(!folder.exists());
    }

    #[test]
    fn a_folder_is_worked_in_for_as_long_as_a_git_is_in_it() {
        let folder = std::env::temp_dir().join(format!("boite-worked-{}", std::process::id()));
        fs::create_dir_all(folder.join("inside")).unwrap();
        let waits = |program: PathBuf, words: &[&str]| {
            let mut program = std::process::Command::new(program);
            program.args(words).current_dir(folder.join("inside"));
            program.stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap()
        };
        let ends = |mut program: Child| {
            drop(program.stdin.take());
            assert!(program.wait().unwrap().success());
        };
        let of_a_person = waits("cat".into(), &[]);
        assert!(!is_worked_in(&folder));
        let git = waits(crate::git(), &["hash-object", "--stdin"]);
        let began = Instant::now();
        while !is_worked_in(&folder) {
            assert!(began.elapsed() < Duration::from_secs(20), "nobody is seen in it");
            sleep(Duration::from_millis(10));
        }
        assert!(is_worked_in(&folder.join("inside")));
        ends(git);
        assert!(!is_worked_in(&folder));
        ends(of_a_person);
        fs::remove_dir_all(folder).unwrap();
    }
}
