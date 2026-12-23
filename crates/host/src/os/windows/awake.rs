//! What keeps the machine from going to sleep.

use std::{
    future::pending,
    sync::mpsc::{Sender, channel},
    thread,
};
use tokio::sync::oneshot;
use windows_sys::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};

/// The machine does not go to sleep by itself for as long as this is kept, nor once this process is gone. Its screen
/// may.
pub struct Awake(#[expect(dead_code, reason = "held, never read")] Sender<()>);

impl Awake {
    /// Whether this machine can be held back.
    pub fn is_possible() -> bool {
        true
    }

    pub async fn hold() -> Option<Self> {
        let (kept, dropped) = channel::<()>();
        let (says, said) = oneshot::channel();
        // It is asked for by a thread, and for as long as that one does not say otherwise.
        thread::spawn(move || {
            // SAFETY: it takes flags, and no address.
            let _ = says.send(unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) } != 0);
            let _ = dropped.recv();
            // SAFETY: the same.
            unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
        });
        said.await.unwrap_or(false).then_some(Self(kept))
    }

    /// Ends when the machine is not held back any more, though this still is kept.
    pub async fn lost(&mut self) {
        pending().await
    }
}
