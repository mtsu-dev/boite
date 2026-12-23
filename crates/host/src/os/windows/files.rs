//! Files opened as they were looked at, whatever takes their place meanwhile.

use super::tree::identity_of;
use std::{
    ffi::OsString,
    fs::{File, OpenOptions},
    io,
    os::windows::{ffi::OsStringExt, fs::OpenOptionsExt},
    path::{Path, PathBuf},
    ptr, slice,
};
use windows_sys::Win32::{
    Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY, FILE_SHARE_READ, FILE_SHARE_WRITE},
    System::Com::CoTaskMemFree,
    UI::Shell::{FOLDERID_Documents, SHGetKnownFolderPath},
};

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

/// Where a path leads once every link is followed, written as other programs take it: Git makes no worktree below
/// `\\?\C:\`, and Explorer opens nothing there.
pub fn canonical(path: &Path) -> io::Result<PathBuf> {
    let real = path.canonicalize()?;
    let Some(rest) = real.to_str().and_then(|real| real.strip_prefix(r"\\?\")) else { return Ok(real) };
    Ok(rest.strip_prefix(r"UNC\").map_or_else(|| rest.into(), |share| format!(r"\\{share}").into()))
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
