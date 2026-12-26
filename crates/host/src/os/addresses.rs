//! When an address of this machine comes or goes, where `if-watch` says it.

use if_watch::tokio::IfWatcher;
use std::{future::poll_fn, io};

pub struct Addresses(IfWatcher);

impl Addresses {
    pub fn open() -> io::Result<Self> {
        IfWatcher::new().map(Self)
    }

    /// Returns once an address came or went.
    pub async fn next(&mut self) -> io::Result<()> {
        poll_fn(|context| self.0.poll_if_event(context)).await.map(drop)
    }
}
