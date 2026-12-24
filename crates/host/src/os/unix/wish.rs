//! How this process is asked to end.

use super::system;
use crate::os::Wish;
use tokio::{
    signal::unix::{SignalKind, signal},
    task::spawn_blocking,
};

/// Waits until this process is asked to end.
pub async fn told_to_end() -> Wish {
    let on = |kind| signal(kind).expect("signals can be heard");
    let (mut service, mut stop) = (on(SignalKind::terminate()), on(SignalKind::quit()));
    let (mut key, mut terminal) = (on(SignalKind::interrupt()), on(SignalKind::hangup()));
    tokio::select! {
        _ = service.recv() => {
            let is_stopped = spawn_blocking(system::is_stopped).await.unwrap_or(false);
            if is_stopped { Wish::Stop } else { Wish::Restart }
        }
        _ = stop.recv() => Wish::Stop,
        _ = key.recv() => Wish::Close,
        _ = terminal.recv() => Wish::Close,
    }
}
