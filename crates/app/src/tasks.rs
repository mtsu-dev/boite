//! What is done beside the window, and what waits. A program has threads for it. A page has one, which its browser lends
//! between two pictures: `browser/tasks.rs` is the same for it.

use std::{
    io,
    sync::mpsc::{Sender, channel},
    thread,
};
use tokio::runtime::{Builder, Handle};
pub use tokio::time::{Instant, sleep, sleep_until};

/// Those that share the thread of one that lasts.
pub struct Tasks(Handle);

impl Tasks {
    /// Begins one that lasts, on a thread that has this name.
    pub fn begin<F: Future<Output = ()>>(name: &str, job: impl FnOnce() -> F + Send + 'static) -> io::Result<Self> {
        let runtime = Builder::new_current_thread().enable_all().build()?;
        let handle = runtime.handle().clone();
        thread::Builder::new().name(name.into()).spawn(move || runtime.block_on(job()))?;
        Ok(Self(handle))
    }

    pub fn spawn(&self, job: impl Future<Output = ()> + Send + 'static) {
        self.0.spawn(job);
    }
}

/// Does what waits without letting anybody else go on, for as long as it lasts. A page has no such thing.
pub fn apart(name: &str, job: impl FnOnce() + Send + 'static) -> io::Result<()> {
    thread::Builder::new().name(name.into()).spawn(job).map(drop)
}

/// What may be given to another thread.
pub trait Goes: Send + 'static {}
impl<T: Send + 'static> Goes for T {}

/// Does what takes a while.
pub fn aside(job: impl FnOnce() + Send + 'static) {
    thread::spawn(job);
}

/// The same for what waits for something else.
pub fn later<F: Future<Output = ()>>(job: impl FnOnce() -> F + Goes) {
    thread::spawn(move || {
        if let Ok(runtime) = Builder::new_current_thread().enable_all().build() {
            runtime.block_on(job());
        }
    });
}

/// Does the same thing with all that it is given, one after the other, until it is let go.
pub struct Hand<T>(Sender<T>);

impl<T: Send + 'static> Hand<T> {
    /// What does it is made where it is done.
    pub fn new<J: FnMut(T)>(name: &str, job: impl FnOnce() -> J + Send + 'static) -> io::Result<Self> {
        let (gives, given) = channel();
        thread::Builder::new().name(name.into()).spawn(move || given.into_iter().for_each(job()))?;
        Ok(Self(gives))
    }

    /// Whether it will be done.
    pub fn give(&self, one: T) -> bool {
        self.0.send(one).is_ok()
    }
}
