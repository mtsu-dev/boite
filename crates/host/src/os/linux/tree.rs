//! What changes in a folder and in all that are in it.

use crate::os::Enters;
use rustix::{
    fd::OwnedFd,
    fs::inotify::{CreateFlags, ReadFlags, Reader, WatchFlags, add_watch, init, remove_watch},
    io::Errno,
};
use std::{
    collections::HashMap,
    fs, io,
    mem::MaybeUninit,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use tokio::io::{Interest, unix::AsyncFd};

/// What tells a folder from another that takes its place.
pub fn identity(folder: &Path) -> io::Result<[u64; 2]> {
    fs::metadata(folder).map(|found| [found.dev(), found.ino()])
}

/// Tells which files of a folder change, by their paths in it. Linux watches one folder at a time.
pub struct Tree {
    told: AsyncFd<OwnedFd>,
    root: PathBuf,
    /// The folders that are watched, by their paths in the root. `None` for one that the root is in.
    folders: HashMap<i32, Option<String>>,
    enters: Enters,
    most: usize,
}

impl Tree {
    /// Watches at most this many folders: those that `enters` holds for, and never through a link.
    pub fn open(root: &Path, enters: Enters, most: usize) -> io::Result<Self> {
        let told = init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK)?;
        // SAFETY: it is one open file, and nobody else has it.
        let told = unsafe { AsyncFd::register_with_interest(told, Interest::READABLE) }?;
        let mut tree = Self { told, root: root.into(), folders: HashMap::new(), enters, most };
        tree.walk(String::new(), &mut vec![])?;
        // One of these that moves takes the root with it, and the root hears nothing.
        for above in root.ancestors().skip(1) {
            let gone = WatchFlags::MOVE_SELF | WatchFlags::DELETE_SELF | WatchFlags::ONLYDIR;
            // A folder that may not be read moves unseen.
            if let Ok(watch) = add_watch(tree.told.get_ref(), above, gone) {
                tree.folders.insert(watch, None);
            }
        }
        Ok(tree)
    }

    /// What changed since the last time. An error when that cannot be told any more: the root is gone, or too much
    /// happened at once.
    pub async fn next(&mut self) -> io::Result<Vec<String>> {
        loop {
            let mut ready = self.told.readable().await?;
            let mut heard = vec![];
            let read = ready.try_io(|told| listen(told.get_ref(), &mut heard));
            if let Ok(read) = read {
                read?;
            }
            let mut found = vec![];
            for (watch, what, name) in heard {
                self.take(watch, what, name, &mut found)?;
            }
            if !found.is_empty() {
                return Ok(found);
            }
        }
    }

    fn take(&mut self, watch: i32, what: ReadFlags, name: Option<String>, found: &mut Vec<String>) -> io::Result<()> {
        if what.contains(ReadFlags::QUEUE_OVERFLOW) {
            return Err(io::Error::other("too many changes at once"));
        }
        let Some(folder) = self.folders.get(&watch) else { return Ok(()) };
        let is_root = folder.as_ref().is_none_or(String::is_empty);
        if is_root && what.intersects(ReadFlags::MOVE_SELF | ReadFlags::DELETE_SELF | ReadFlags::UNMOUNT) {
            return Err(io::ErrorKind::NotFound.into());
        }
        if what.contains(ReadFlags::IGNORED) {
            self.folders.remove(&watch);
            return Ok(());
        }
        let (Some(folder), Some(name)) = (folder, name) else { return Ok(()) };
        let path = under(folder, &name);
        if !what.contains(ReadFlags::ISDIR) {
            found.push(path);
        } else if what.intersects(ReadFlags::CREATE | ReadFlags::MOVED_TO) {
            // What was put in it before it was watched is new as well.
            self.walk(path, found)?;
        } else if what.intersects(ReadFlags::DELETE | ReadFlags::MOVED_FROM) {
            self.leave(&path);
            found.push(path);
        }
        Ok(())
    }

    /// Watches a folder and those in it, and adds the files there are.
    fn walk(&mut self, first: String, found: &mut Vec<String>) -> io::Result<()> {
        let what = WatchFlags::CREATE | WatchFlags::MODIFY | WatchFlags::ATTRIB | WatchFlags::MOVE | WatchFlags::DELETE;
        let what =
            what | WatchFlags::DELETE_SELF | WatchFlags::MOVE_SELF | WatchFlags::ONLYDIR | WatchFlags::DONT_FOLLOW;
        let mut next = vec![first];
        while let Some(folder) = next.pop() {
            let is_root = folder.is_empty();
            if !is_root && !(self.enters)(&folder) {
                continue;
            }
            let at = self.root.join(&folder);
            let watch = match add_watch(self.told.get_ref(), &at, what) {
                Ok(watch) => watch,
                Err(Errno::NOSPC) => return Err(io::ErrorKind::QuotaExceeded.into()),
                Err(error) if is_root => return Err(error.into()),
                // It went meanwhile, or is not ours to read.
                Err(_) => continue,
            };
            self.folders.insert(watch, Some(folder.clone()));
            if self.folders.values().flatten().count() > self.most {
                return Err(io::ErrorKind::QuotaExceeded.into());
            }
            for entry in fs::read_dir(at).into_iter().flatten().flatten() {
                let path = under(&folder, &entry.file_name().to_string_lossy());
                let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
                if is_folder { &mut next } else { &mut *found }.push(path);
            }
        }
        Ok(())
    }

    /// One that was moved away is still there for the system.
    fn leave(&mut self, path: &str) {
        let is_in =
            |folder: &str| folder.strip_prefix(path).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
        let gone = |folder: &Option<String>| folder.as_deref().is_some_and(is_in);
        for (watch, _) in self.folders.extract_if(|_, folder| gone(folder)) {
            // Of one that was removed there is nothing left to stop.
            let _ = remove_watch(self.told.get_ref(), watch);
        }
    }
}

fn under(folder: &str, name: &str) -> String {
    if folder.is_empty() { name.into() } else { format!("{folder}/{name}") }
}

/// Reads until nothing is left, which is an error that says so.
fn listen(told: &OwnedFd, heard: &mut Vec<(i32, ReadFlags, Option<String>)>) -> io::Result<()> {
    let mut space = [MaybeUninit::uninit(); 16 * 1024];
    let mut reader = Reader::new(told, &mut space);
    loop {
        match reader.next() {
            Ok(event) => {
                let name = event.file_name().map(|name| name.to_string_lossy().into_owned());
                heard.push((event.wd(), event.events(), name));
            }
            Err(Errno::AGAIN) if !heard.is_empty() => return Ok(()),
            Err(error) => return Err(error.into()),
        }
        // The rest comes after these: a flood does not wait in memory.
        if reader.is_buffer_empty() && heard.len() > 4_096 {
            return Ok(());
        }
    }
}
