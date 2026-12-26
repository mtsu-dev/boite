//! What changes in a folder and in all that are in it.

use super::{Changes, checked, is_at};
use crate::os::{Enters, came::add};
use std::{
    fs::{File, OpenOptions},
    io,
    mem::zeroed,
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    ptr::{null, null_mut},
    sync::Arc,
    thread,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use windows_sys::Win32::{
    Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
    Storage::FileSystem::{
        FILE_ACTION_ADDED, FILE_ACTION_REMOVED, FILE_ACTION_RENAMED_NEW_NAME, FILE_ACTION_RENAMED_OLD_NAME,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_DIR_NAME,
        FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, ReadDirectoryChangesW,
    },
    System::{
        IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
        Threading::{CreateEventW, SetEvent, WaitForMultipleObjects},
    },
};

/// When to look whether the folder is still there though nobody said a thing, in milliseconds. The folder above it says
/// when it gets another name, and Windows gives none to one further up while a folder below is held open. A disk of
/// another machine may.
const LOOK: u32 = 300_000;

/// The folder above has something to say, the third that is waited for.
const NAMES: u32 = WAIT_OBJECT_0 + 2;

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

pub(super) fn event() -> io::Result<OwnedHandle> {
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
    // A disk has nothing above it, and gets no other name.
    let above = root.parent().and_then(|folder| Changes::of_folders(folder).ok());
    // As many words as fit in the answer of a folder on another machine.
    let mut space = vec![0u32; 16 * 1024];
    loop {
        // SAFETY: the space and `reading` stay where they are until the system is done with them: it has ended, or it
        // was cancelled and that was waited for.
        let length = unsafe {
            let mut reading: OVERLAPPED = zeroed();
            reading.hEvent = ready.as_raw_handle();
            let (at, size) = (space.as_mut_ptr().cast(), (space.len() * 4) as u32);
            checked(ReadDirectoryChangesW(handle, at, size, 1, what, null_mut(), &mut reading, None))?;
            let _ = began.send(());
            let any = [ready.as_raw_handle(), stop.as_raw_handle(), above.as_ref().map_or(null_mut(), Changes::handle)];
            let mut told = NAMES;
            let mut is_there = true;
            while matches!(told, NAMES | WAIT_TIMEOUT) && is_there {
                told = WaitForMultipleObjects(2 + u32::from(above.is_some()), any.as_ptr(), 0, LOOK);
                if let Some(above) = above.as_ref().filter(|_| told == NAMES) {
                    above.again()?;
                }
                is_there = is_at(folder, root);
            }
            let is_stopped = !matches!(told, WAIT_OBJECT_0 | NAMES | WAIT_TIMEOUT);
            if told != WAIT_OBJECT_0 {
                CancelIoEx(handle, &reading);
            }
            let mut length = 0;
            let read = checked(GetOverlappedResult(handle, &reading, &mut length, 1));
            if is_stopped {
                return Ok(());
            }
            if !is_there {
                return Err(io::Error::other("the folder is not where it was"));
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
            add(root, path, is_new, is_gone, enters, &mut found);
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
