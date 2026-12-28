//! Which file a path leads to, who has it, and files opened as they were looked at.

use super::checked;
use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io,
    mem::zeroed,
    os::windows::{
        ffi::OsStringExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Component, Path, PathBuf, Prefix, absolute},
    ptr, slice,
};
use windows_sys::Win32::{
    Foundation::{ERROR_ACCESS_DENIED, ERROR_DIR_NOT_EMPTY, ERROR_SHARING_VIOLATION},
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, DELETE, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_LIST_DIRECTORY, FILE_SHARE_READ, FILE_SHARE_WRITE, GetFileInformationByHandle, LOCKFILE_EXCLUSIVE_LOCK,
        LOCKFILE_FAIL_IMMEDIATELY, LockFileEx,
    },
    System::{Com::CoTaskMemFree, IO::OVERLAPPED},
    UI::Shell::{FOLDERID_Documents, SHGetKnownFolderPath},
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
    identity_of(&OpenOptions::new().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(folder)?)
}

/// Whether a program has it as the folder it works in: then the system lets nobody remove it.
pub fn is_worked_in(folder: &Path) -> bool {
    let removes = OpenOptions::new().access_mode(DELETE).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(folder);
    removes.is_err_and(|error| error.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32))
}

/// Whether a program has this file open, this one included: then the system gives it to nobody alone.
pub fn is_open(file: &Path) -> bool {
    let alone = OpenOptions::new().read(true).share_mode(0).open(file);
    alone.is_err_and(|error| error.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32))
}

/// Opens a file. One in a cloud drive is a link of a kind, so a link is followed: its identity tells on it.
pub fn open_file(path: &Path, writing: bool) -> io::Result<File> {
    OpenOptions::new().read(!writing).write(writing).open(path)
}

/// Makes a file in a folder that is still the one with this identity. Held like this, it takes no other name.
pub fn new_file(folder: &Path, identity: [u64; 2], name: &str) -> io::Result<File> {
    let held = OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(folder)?;
    if identity_of(&held)? != identity {
        return Err(io::Error::other("another folder took its place"));
    }
    OpenOptions::new().write(true).create_new(true).open(folder.join(name))
}

/// The folder of a person's documents as Explorer shows it: a cloud drive or the person may have moved it.
pub fn documents() -> Option<PathBuf> {
    let mut found = ptr::null_mut();
    // SAFETY: the folder is a constant of Windows, no other user is named, and `found` lives through the call.
    let result = unsafe { SHGetKnownFolderPath(&FOLDERID_Documents, 0, ptr::null_mut(), &mut found) };
    let path = (result == 0 && !found.is_null()).then(|| {
        // SAFETY: Windows ends what it wrote with a zero, and nothing is read past that.
        let length = (0..).take_while(|&at| unsafe { *found.add(at) } != 0).count();
        // SAFETY: that much was just read.
        OsString::from_wide(unsafe { slice::from_raw_parts(found, length) })
    });
    // SAFETY: it is ours to free, whatever the result was, and nothing of it is used after this.
    unsafe { CoTaskMemFree(found.cast()) };
    path.filter(|path| !path.is_empty()).map(PathBuf::from)
}

/// What tells a file from the same one after a change: a write moves its date, and another file in its place is of
/// another day.
pub fn stamp(path: &Path) -> Option<[i128; 4]> {
    let about = fs::metadata(path).ok()?;
    Some([0, about.file_size().into(), about.last_write_time().into(), about.creation_time().into()])
}

/// Whether a path still names this file.
pub fn is_at(file: &File, path: &Path) -> bool {
    identity_of(file).is_ok_and(|own| identity(path).is_ok_and(|there| there == own))
}

/// Whether an open file is the one at this path, and has no other name.
pub fn is_only_name(file: &File, path: &Path) -> bool {
    let named = OpenOptions::new().access_mode(0).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path);
    let is_it = |named: File| identity_of(file).is_ok_and(|own| identity_of(&named).is_ok_and(|there| there == own));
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

/// What tells an open file from another that takes its place.
pub fn identity_of(file: &File) -> io::Result<[u64; 2]> {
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
