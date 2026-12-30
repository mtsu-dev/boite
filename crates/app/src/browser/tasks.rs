//! What is done beside the window in a page, which has one thread: each task has it between two pictures.

use js_sys::{Function, Promise};
use std::{io, time::Duration};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use wasm_bindgen_futures::{JsFuture, spawn_local};
pub use web_time::Instant;

pub struct Tasks;

impl Tasks {
    pub fn begin<F: Future<Output = ()> + 'static>(
        _: &str,
        job: impl FnOnce() -> F + Send + 'static,
    ) -> io::Result<Self> {
        spawn_local(job());
        Ok(Self)
    }

    pub fn spawn(&self, job: impl Future<Output = ()> + 'static) {
        spawn_local(job);
    }
}

pub fn apart(_: &str, _: impl FnOnce() + Send + 'static) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Nothing leaves the one thread there is.
pub trait Goes: 'static {}
impl<T: 'static> Goes for T {}

pub fn aside(job: impl FnOnce() + Send + 'static) {
    spawn_local(async move {
        // The picture that asked for it is shown first.
        sleep(Duration::ZERO).await;
        job();
    });
}

pub fn later<F: Future<Output = ()> + 'static>(job: impl FnOnce() -> F + Goes) {
    spawn_local(job());
}

pub struct Hand<T>(UnboundedSender<T>);

impl<T: Send + 'static> Hand<T> {
    pub fn new<J: FnMut(T) + 'static>(_: &str, job: impl FnOnce() -> J + Send + 'static) -> io::Result<Self> {
        let (gives, mut given) = unbounded_channel();
        spawn_local(async move {
            let mut job = job();
            while let Some(one) = given.recv().await {
                sleep(Duration::ZERO).await;
                job(one);
            }
        });
        Ok(Self(gives))
    }

    pub fn give(&self, one: T) -> bool {
        self.0.send(one).is_ok()
    }
}

/// The browser takes no less than some milliseconds for it.
pub async fn sleep(time: Duration) {
    let time = i32::try_from(time.as_millis()).unwrap_or(i32::MAX);
    let mut wait = |done: Function, _: Function| {
        if let Some(window) = web_sys::window() {
            let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&done, time);
        }
    };
    let _ = JsFuture::from(Promise::new(&mut wait)).await;
}

pub async fn sleep_until(at: Instant) {
    sleep(at.saturating_duration_since(Instant::now())).await;
}
