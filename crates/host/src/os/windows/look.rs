//! Files as they are, never what a link leads to.

use super::checked;
use crate::os::{Kind, Look};
use std::{
    fs::File,
    io,
    mem::zeroed,
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::Path,
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_BASIC_INFO,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FileBasicInfo,
    GetFileInformationByHandle, GetFileInformationByHandleEx,
};

/// What is at a path.
pub fn look(path: &Path) -> io::Result<Look> {
    let flags = FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT;
    look_at(&File::options().access_mode(FILE_READ_ATTRIBUTES).custom_flags(flags).open(path)?)
}

/// What an open file is, whatever has its path by now.
pub fn look_at(file: &File) -> io::Result<Look> {
    // SAFETY: zeros are a value of both, the handle is open, and each call is told how large its place is.
    let (found, times) = unsafe {
        let (mut found, mut times): (BY_HANDLE_FILE_INFORMATION, FILE_BASIC_INFO) = (zeroed(), zeroed());
        checked(GetFileInformationByHandle(file.as_raw_handle(), &mut found))?;
        let size = size_of::<FILE_BASIC_INFO>() as u32;
        checked(GetFileInformationByHandleEx(file.as_raw_handle(), FileBasicInfo, (&raw mut times).cast(), size))?;
        (found, times)
    };
    let is = |attribute: u32| found.dwFileAttributes & attribute != 0;
    let whole = |high: u32, low: u32| u64::from(high) << 32 | u64::from(low);
    // The system counts tenths of a microsecond since 1601.
    let time = |ticks: i64| (i128::from(ticks) - 116_444_736_000_000_000) * 100;
    Ok(Look {
        kind: match () {
            () if is(FILE_ATTRIBUTE_REPARSE_POINT) => Kind::Other,
            () if is(FILE_ATTRIBUTE_DIRECTORY) => Kind::Folder,
            () => Kind::File,
        },
        links: found.nNumberOfLinks.into(),
        id: [found.dwVolumeSerialNumber.into(), whole(found.nFileIndexHigh, found.nFileIndexLow)],
        size: whole(found.nFileSizeHigh, found.nFileSizeLow),
        written: time(times.LastWriteTime),
        changed: time(times.ChangeTime),
        mode: 0o666,
    })
}

/// Opens a file that is there. A link is opened as what it is, which is no file.
pub fn open_itself(path: &Path, writes: bool) -> io::Result<File> {
    File::options().read(true).write(writes).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path)
}

/// Makes a file where there is nothing, not even a link.
pub fn make_file(path: &Path, _look: &Look) -> io::Result<File> {
    File::options().write(true).create_new(true).open(path)
}
