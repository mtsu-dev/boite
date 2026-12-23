//! Which file a path leads to, and who has it.

use super::checked;
use std::{
    ffi::OsString,
    fs::{File, OpenOptions},
    io,
    mem::zeroed,
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::{Component, Path, PathBuf, Prefix, absolute},
};
use windows_sys::Win32::{
    Foundation::{ERROR_ACCESS_DENIED, ERROR_DIR_NOT_EMPTY, ERROR_SHARING_VIOLATION},
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        GetFileInformationByHandle, LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY, LockFileEx,
    },
    System::IO::OVERLAPPED,
};

/// Where a path leads once each link is followed, as everybody writes it. The system says `\\?\D:\folder`, which Git
/// and Chrome refuse and a person does not know. That form stays for what no other can name, such as `ends with a dot.`
///
/// `.netrc::$DATA` is `.netrc` by a name that no rule on names knows, so what has such a part leads nowhere.
#[expect(clippy::disallowed_methods, reason = "this is what everything else goes through")]
pub fn real(path: impl AsRef<Path>) -> io::Result<PathBuf> {
    let is_stream = |part| matches!(part, Component::Normal(name) if name.as_encoded_bytes().contains(&b':'));
    if path.as_ref().components().any(is_stream) {
        return Err(io::ErrorKind::InvalidFilename.into());
    }
    let found = path.as_ref().canonicalize()?;
    let mut parts = found.components();
    let Some(Component::Prefix(start)) = parts.next() else { return Ok(found) };
    let mut plain = match start.kind() {
        Prefix::VerbatimDisk(disk) => OsString::from(format!("{}:", char::from(disk))),
        Prefix::VerbatimUNC(server, share) => [r"\\".as_ref(), server, r"\".as_ref(), share].into_iter().collect(),
        _ => return Ok(found),
    };
    plain.push(parts.as_path());
    let plain = PathBuf::from(plain);
    // The system reads a plain path its own way: what comes out different is another file.
    Ok(if absolute(&plain).is_ok_and(|read| read == plain) { plain } else { found })
}

/// What tells a folder from another that takes its place.
pub fn identity(folder: &Path) -> io::Result<[u64; 2]> {
    number(&OpenOptions::new().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(folder)?)
}

/// Whether a path still names this file.
pub fn is_at(file: &File, path: &Path) -> bool {
    number(file).is_ok_and(|own| identity(path).is_ok_and(|there| there == own))
}

/// Whether an open file is the one at this path, and has no other name.
pub fn is_only_name(file: &File, path: &Path) -> bool {
    let named = OpenOptions::new().access_mode(0).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path);
    let is_it = |named: File| number(file).is_ok_and(|own| number(&named).is_ok_and(|there| there == own));
    about(file).is_ok_and(|found| found.nNumberOfLinks == 1) && named.is_ok_and(is_it)
}

fn about(file: &File) -> io::Result<BY_HANDLE_FILE_INFORMATION> {
    // SAFETY: zeros are a value of it, and the handle is open.
    unsafe {
        let mut found: BY_HANDLE_FILE_INFORMATION = zeroed();
        checked(GetFileInformationByHandle(file.as_raw_handle(), &mut found))?;
        Ok(found)
    }
}

fn number(file: &File) -> io::Result<[u64; 2]> {
    let found = about(file)?;
    let index = u64::from(found.nFileIndexHigh) << 32 | u64::from(found.nFileIndexLow);
    Ok([found.dwVolumeSerialNumber.into(), index])
}

/// Makes this process the only one to have a file, until it closes it. Whether it could.
///
/// Nobody else reads what is locked here, so it is one byte far beyond all that is written: the window, the installer
/// and the Boite before this one read who has the file, and lock this same byte.
pub fn hold(file: &File) -> bool {
    // SAFETY: zeros are a value of it, the handle is open, and the call is over when it returns.
    unsafe {
        let mut place: OVERLAPPED = zeroed();
        place.Anonymous.Anonymous.OffsetHigh = 0x4000_0000;
        let how = LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY;
        LockFileEx(file.as_raw_handle(), how, 0, 1, 0, &mut place) != 0
    }
}

/// Whether a folder stays because of a process that still uses it, or a file of it.
pub fn is_held(error: &io::Error) -> bool {
    let codes = [ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION, ERROR_DIR_NOT_EMPTY];
    error.raw_os_error().is_some_and(|code| codes.contains(&(code as u32)))
}

/// Who may empty a folder comes with the one it is in.
pub fn open_up(_folder: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs, process};

    #[test]
    fn a_path_is_said_as_everybody_writes_it() {
        let folder = env::temp_dir().join(format!("boite-real-{}", process::id()));
        fs::create_dir_all(folder.join("é b")).unwrap();
        let real_folder = real(&folder).unwrap();
        assert!(!real_folder.to_string_lossy().starts_with(r"\\?\"), "{}", real_folder.display());
        assert_eq!(real(folder.join(r"é b\..\É B")).unwrap(), real_folder.join("é b"));
        fs::write(folder.join(".netrc"), "").unwrap();
        assert_eq!(real(folder.join(".NETRC")).unwrap(), real_folder.join(".netrc"));
        assert!(fs::exists(folder.join(".netrc::$DATA")).unwrap() && real(folder.join(".netrc::$DATA")).is_err());
        // Only that form can say this name: the plain one is the name without its dot.
        let odd = PathBuf::from(format!(r"\\?\{}\odd.", real_folder.display()));
        fs::create_dir(&odd).unwrap();
        assert_eq!(real(&odd).unwrap(), odd);
        // Every disk is shared with the administrators of its machine, and the tests of GitHub run as one.
        let there = real_folder.to_string_lossy().replacen(':', "$", 1);
        let shared = PathBuf::from(format!(r"\\localhost\{there}"));
        if shared.exists() {
            assert_eq!(real(&shared).unwrap(), shared);
        }
        fs::remove_dir_all(format!(r"\\?\{}", real_folder.display())).unwrap();
    }
}
