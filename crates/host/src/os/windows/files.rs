//! Files opened as they were looked at, whatever takes their place meanwhile.

use super::tree::identity_of;
use std::{
    fs::{File, OpenOptions},
    io,
    os::windows::fs::OpenOptionsExt,
    path::Path,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY, FILE_SHARE_READ, FILE_SHARE_WRITE,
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
