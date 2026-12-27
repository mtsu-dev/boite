//! Has the core hand over its work before its program is replaced, and keeps another from starting meanwhile.

use super::Why;
use crate::desk::{
    http::ask,
    record::{Record, is_held},
};
use std::{
    fs::File,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::{
    sync::watch,
    time::{Instant, sleep},
};

/// How long the core may take to answer, then to end: a turn has 30 seconds for the tool it is in, then stops.
const ANSWERS: Duration = Duration::from_secs(10);
const ENDS: Duration = Duration::from_secs(60);
/// Before a core that is not ready is asked again.
const AGAIN: Duration = Duration::from_millis(250);
const LOOK: Duration = Duration::from_millis(50);

/// What the window's way to its core waits at while its program is replaced.
#[derive(Default)]
pub struct Gate {
    closed: watch::Sender<bool>,
    /// The person changed their mind.
    cancelled: AtomicBool,
}

impl Gate {
    pub fn close(&self) {
        self.cancelled.store(false, Ordering::Relaxed);
        self.closed.send_replace(true);
    }

    pub fn open(&self) {
        self.closed.send_replace(false);
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// Until a core may be looked for.
    pub async fn opens(&self) {
        let _ = self.closed.subscribe().wait_for(|closed| !closed).await;
    }
}

/// Ends the core of this folder. One that works is only asked to when `waits`: it hands its turns to the next. Gives what
/// keeps another from starting, or `None` for why when it was not to be.
pub fn stop(folder: &Path, gate: &Gate, waits: bool, ended: &dyn Fn()) -> Result<Option<File>, Option<Why>> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
    let runtime = runtime.map_err(|error| Some(error.into()))?;
    runtime.block_on(end(folder, gate, waits, ended))?;
    let lock = File::options().read(true).write(true).create(true).truncate(false).open(folder.join("core.lock"));
    let lock = lock.map_err(|error| Some(error.into()))?;
    // One that was started by something else in between is the core now.
    lock.try_lock().map_err(|_| Some(Why::Core))?;
    Ok(Some(lock))
}

async fn end(folder: &Path, gate: &Gate, waits: bool, ended: &dyn Fn()) -> Result<(), Option<Why>> {
    // One that is older knows only the second way.
    let mut way = if waits { "shutdown-for-update" } else { "shutdown-if-idle" };
    loop {
        if gate.cancelled.load(Ordering::Relaxed) {
            return Err(None);
        }
        let core = Record::read(folder).filter(|_| is_held(folder));
        let Some(core) = core else { break };
        let line = format!("POST /{way}?pid={}", core.pid);
        match ask(&core.address(), &line, &core.token, ANSWERS).await {
            Some((200..=299, _)) => break,
            Some((409, _)) if waits => sleep(AGAIN).await,
            Some((409, _)) => return Err(None),
            Some((404, _)) if way == "shutdown-for-update" => way = "shutdown-if-idle",
            _ if !is_held(folder) => break,
            _ => return Err(Some(Why::Core)),
        }
    }
    ended();
    let began = Instant::now();
    while is_held(folder) {
        if began.elapsed() > ENDS {
            return Err(Some(Why::Core));
        }
        sleep(LOOK).await;
    }
    Ok(())
}
