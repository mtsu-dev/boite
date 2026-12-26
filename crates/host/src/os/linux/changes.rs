//! What changes in a folder.

use rustix::{
    fd::OwnedFd,
    fs::inotify::{CreateFlags, WatchFlags, add_watch, init},
    io::read,
};
use std::{io, path::Path};

/// Tells that files or folders of a folder came, went or were written, or that it went itself.
pub struct Changes(OwnedFd);

impl Changes {
    pub fn of(folder: &Path) -> io::Result<Self> {
        let told = init(CreateFlags::CLOEXEC)?;
        // A file counts once it is closed. The journal stays open, so its writes wake nobody.
        let what = WatchFlags::CREATE | WatchFlags::CLOSE_WRITE | WatchFlags::MOVE | WatchFlags::DELETE;
        // That it was removed is told of any folder.
        add_watch(&told, folder, what | WatchFlags::MOVE_SELF)?;
        Ok(Self(told))
    }

    /// Blocks its thread until there was one, or several, since the last time.
    pub fn wait(&self) -> io::Result<()> {
        read(&self.0, &mut [0; 4096]).map(drop).map_err(Into::into)
    }
}
