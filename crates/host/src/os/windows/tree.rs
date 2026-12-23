//! What changes in a folder and in all that are in it.

use super::checked;
use crate::os::Enters;
use std::{
    fs::{self, File, OpenOptions},
    io,
    mem::zeroed,
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    ptr::null,
    sync::Arc,
    thread,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use windows_sys::Win32::{
    Foundation::WAIT_OBJECT_0,
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ACTION_ADDED, FILE_ACTION_REMOVED, FILE_ACTION_RENAMED_NEW_NAME,
        FILE_ACTION_RENAMED_OLD_NAME, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY,
        FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
        FILE_NOTIFY_CHANGE_SIZE, GetFileInformationByHandle, ReadDirectoryChangesW,
    },
    System::{
        IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
        Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects},
    },
};

/// What tells a folder from another that takes its place.
pub fn identity(folder: &Path) -> io::Result<[u64; 2]> {
    identity_of(&OpenOptions::new().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(folder)?)
}

/// What tells an open file from another that takes its place.
pub fn identity_of(file: &File) -> io::Result<[u64; 2]> {
    // SAFETY: zeros are a value of it, and the handle is open.
    let found = unsafe {
        let mut found: BY_HANDLE_FILE_INFORMATION = zeroed();
        checked(GetFileInformationByHandle(file.as_raw_handle(), &mut found))?;
        found
    };
    let index = u64::from(found.nFileIndexHigh) << 32 | u64::from(found.nFileIndexLow);
    Ok([found.dwVolumeSerialNumber.into(), index])
}

/// Tells which files of a folder change, by their paths in it. A thread listens for as long as this lives.
pub struct Tree {
    heard: UnboundedReceiver<io::Result<Vec<String>>>,
    stop: Arc<OwnedHandle>,
}

impl Tree {
    /// Windows watches a folder with all in it, however many there are.
    pub fn open(root: &Path, enters: Enters, _most: usize) -> io::Result<Self> {
        let folder = OpenOptions::new()
            .access_mode(FILE_LIST_DIRECTORY)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED)
            .open(root)?;
        let (tell, heard) = unbounded_channel();
        let (stop, root) = (Arc::new(event()?), root.to_path_buf());
        let stopped = stop.clone();
        let (began, begun) = std::sync::mpsc::channel();
        thread::Builder::new().name("files".into()).spawn(move || {
            if let Err(error) = listen(&folder, &root, &enters, &stopped, &tell, &began) {
                let _ = tell.send(Err(error));
            }
        })?;
        // Before the first reading nothing is kept for it.
        let _ = begun.recv();
        Ok(Self { heard, stop })
    }

    /// What changed since the last time. An error when that cannot be told any more: the root is gone, or too much
    /// happened at once.
    pub async fn next(&mut self) -> io::Result<Vec<String>> {
        self.heard.recv().await.unwrap_or_else(|| Err(io::ErrorKind::BrokenPipe.into()))
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        // SAFETY: the event is open.
        unsafe { SetEvent(self.stop.as_raw_handle()) };
    }
}

fn event() -> io::Result<OwnedHandle> {
    // SAFETY: what it gives is ours to close.
    unsafe {
        let event = CreateEventW(null(), 0, 0, null());
        if event.is_null() { Err(io::Error::last_os_error()) } else { Ok(OwnedHandle::from_raw_handle(event)) }
    }
}

fn listen(
    folder: &File,
    root: &Path,
    enters: &Enters,
    stop: &OwnedHandle,
    tell: &UnboundedSender<io::Result<Vec<String>>>,
    began: &std::sync::mpsc::Sender<()>,
) -> io::Result<()> {
    let what = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME;
    let what = what | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE;
    let (ready, handle) = (event()?, folder.as_raw_handle());
    // As many words as fit in the answer of a folder on another machine.
    let mut space = vec![0u32; 16 * 1024];
    loop {
        // SAFETY: the space and `reading` stay where they are until the system is done with them: it has ended, or it
        // was cancelled and that was waited for.
        let length = unsafe {
            let mut reading: OVERLAPPED = zeroed();
            reading.hEvent = ready.as_raw_handle();
            let (at, size) = (space.as_mut_ptr().cast(), (space.len() * 4) as u32);
            checked(ReadDirectoryChangesW(handle, at, size, 1, what, std::ptr::null_mut(), &mut reading, None))?;
            let _ = began.send(());
            let either = [ready.as_raw_handle(), stop.as_raw_handle()];
            let is_stopped = WaitForMultipleObjects(2, either.as_ptr(), 0, INFINITE) != WAIT_OBJECT_0;
            if is_stopped {
                CancelIoEx(handle, &reading);
            }
            let mut length = 0;
            let read = checked(GetOverlappedResult(handle, &reading, &mut length, 1));
            if is_stopped {
                return Ok(());
            }
            read.map(|()| length as usize)?
        };
        if length == 0 {
            return Err(io::Error::other("too many changes at once"));
        }
        let mut found = vec![];
        for (action, path) in entries(&space[..length.div_ceil(4)]) {
            let is_new = matches!(action, FILE_ACTION_ADDED | FILE_ACTION_RENAMED_NEW_NAME);
            let is_gone = matches!(action, FILE_ACTION_REMOVED | FILE_ACTION_RENAMED_OLD_NAME);
            let kind = fs::symlink_metadata(root.join(&path)).map(|found| found.file_type());
            match kind.is_ok_and(|kind| kind.is_dir()) {
                true if is_new => walk(root, path, enters, &mut found),
                // A folder is written whenever something in it is.
                true if !is_gone => {}
                _ => found.push(path),
            }
        }
        if !found.is_empty() && tell.send(Ok(found)).is_err() {
            return Ok(());
        }
    }
}

/// What the system wrote: the offset of the next entry, what happened, the bytes of the name, and the name.
fn entries(mut space: &[u32]) -> Vec<(u32, String)> {
    let mut found = vec![];
    while let [next, action, bytes, name @ ..] = space {
        let letters = name.iter().flat_map(|two| [*two as u16, (*two >> 16) as u16]).take(*bytes as usize / 2);
        let path = String::from_utf16_lossy(&letters.collect::<Vec<_>>()).replace('\\', "/");
        found.push((*action, path));
        match (*next as usize / 4, space.get(*next as usize / 4..)) {
            (1.., Some(rest)) => space = rest,
            _ => break,
        }
    }
    found
}

/// Adds the files of a folder that came with all that is in it.
fn walk(root: &Path, first: String, enters: &Enters, found: &mut Vec<String>) {
    let mut next = vec![first];
    while let Some(folder) = next.pop() {
        let at: PathBuf = root.join(&folder);
        for entry in fs::read_dir(at).into_iter().flatten().flatten().filter(|_| enters(&folder)) {
            let path = format!("{folder}/{}", entry.file_name().to_string_lossy());
            let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if is_folder { &mut next } else { &mut *found }.push(path);
        }
    }
}
