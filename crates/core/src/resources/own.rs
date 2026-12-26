//! What the core itself uses.

use host::task::spawn_blocking;
use std::{
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    time::Duration,
};
use tokio::time::sleep;

/// The next long request often needs as much memory as the last one.
const REST: Duration = Duration::from_secs(5);

/// Gives back, a while from now, the memory that a long request needed.
pub fn give_back() {
    static IS_DUE: AtomicBool = AtomicBool::new(false);
    if !IS_DUE.swap(true, Relaxed) {
        host::task::spawn(async {
            sleep(REST).await;
            IS_DUE.store(false, Relaxed);
            let _ = spawn_blocking(host::give_back_memory).await;
        });
    }
}
