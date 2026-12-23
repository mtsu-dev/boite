//! What changes in a folder, by itself and with all that are in it.

use super::events::{CREATED, LOST, MOVED, REMOVED, RENAMED, Stream, WRITTEN};
use crate::os::{Enters, came::add};
use std::{
    io,
    path::Path,
    sync::mpsc::{Receiver, channel},
};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

/// Tells that files of a folder came, went or were written.
pub struct Changes {
    heard: Receiver<()>,
    _stream: Stream,
}

impl Changes {
    pub fn of(folder: &Path) -> io::Result<Self> {
        let (tell, heard) = channel();
        let hear = move |told: Vec<(String, u32)>| {
            // A file counts once it is closed. The journal stays open, so its writes wake nobody.
            let counts = |(path, what): &(String, u32)| {
                !path.contains('/') && what & (CREATED | REMOVED | RENAMED | WRITTEN | LOST) != 0
            };
            if told.iter().any(counts) {
                let _ = tell.send(());
            }
        };
        Ok(Self { heard, _stream: Stream::open(folder, Box::new(hear))? })
    }

    /// Blocks its thread until there was one, or several, since the last time.
    pub fn wait(&self) -> io::Result<()> {
        self.heard.recv().map_err(io::Error::other)?;
        self.heard.try_iter().for_each(drop);
        Ok(())
    }
}

/// Tells which files of a folder change, by their paths in it.
pub struct Tree {
    heard: UnboundedReceiver<io::Result<Vec<String>>>,
    _stream: Stream,
}

impl Tree {
    /// The system watches a folder with all in it, however many there are.
    pub fn open(root: &Path, enters: Enters, _most: usize) -> io::Result<Self> {
        let (tell, heard) = unbounded_channel();
        let at = root.to_path_buf();
        let hear = move |told: Vec<(String, u32)>| {
            let mut found = vec![];
            for (path, what) in told {
                if what & (LOST | MOVED) != 0 {
                    let moved = || io::Error::from(io::ErrorKind::NotFound);
                    let lost = || io::Error::other("too many changes at once");
                    let _ = tell.send(Err(if what & MOVED != 0 { moved() } else { lost() }));
                } else if !path.is_empty() {
                    let (is_new, is_gone) = (what & (CREATED | RENAMED) != 0, what & (REMOVED | RENAMED) != 0);
                    add(&at, path, is_new, is_gone, &enters, &mut found);
                }
            }
            if !found.is_empty() {
                let _ = tell.send(Ok(found));
            }
        };
        Ok(Self { heard, _stream: Stream::open(root, Box::new(hear))? })
    }

    /// What changed since the last time. An error when that cannot be told any more: the root is gone, or too much
    /// happened at once.
    pub async fn next(&mut self) -> io::Result<Vec<String>> {
        self.heard.recv().await.unwrap_or_else(|| Err(io::ErrorKind::BrokenPipe.into()))
    }
}
