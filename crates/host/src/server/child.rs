//! One child of the host: what it wrote that the core has not saved, and what it uses.

use super::{Event, traffic::Watched};
use crate::{
    frame::{ChildId, Load, Status, Traffic},
    os::{Group, Moved, Screen, Usage},
};
use bytes::Bytes;
use std::{
    collections::VecDeque,
    sync::Arc,
    thread::available_parallelism,
    time::{Duration, Instant, SystemTime},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::{OwnedSemaphorePermit, Semaphore, mpsc},
    time::sleep,
};

/// How long an agent that closed its output has to end.
const ENDS: Duration = Duration::from_secs(1);
/// Why it is ended if it does not, for whoever reads how its turn went.
pub const MUTE: &[u8] = b"\nIt closed its output and went on without it, so Boite ended it.";

/// A share of the processor over less than this says nothing: the last one stands.
const MOMENT: Duration = Duration::from_millis(400);

pub struct Child {
    pub status: Status,
    pub group: Arc<Group>,
    /// It is held to the bounds of agents.
    pub is_agent: bool,
    pub screen: Option<Screen>,
    pub since: SystemTime,
    pub load: Load,
    /// When it was measured, and how long it had kept a processor by then.
    pub measured: (Instant, Duration),
    pub disk: Watched,
    pub network: Watched,
    pub input: Option<mpsc::UnboundedSender<Bytes>>,
    /// What it wrote and the core has not acknowledged, oldest first.
    pub unread: VecDeque<Bytes>,
    pub unread_from: u64,
    pub room: Arc<Semaphore>,
    /// Whether the connected core asked for its output.
    pub followed: bool,
}

impl Child {
    pub fn is_running(&self) -> bool {
        self.status.exit.is_none()
    }

    /// It is an agent that somebody talks to, and nobody hears it any more.
    pub fn is_mute(&self) -> bool {
        self.is_agent && self.is_running() && self.status.received > 0 && !self.status.closed
    }

    pub fn load(&mut self, Usage { processes, busy, memory, resident }: Usage) -> Load {
        let (now, (then, before)) = (Instant::now(), self.measured);
        (self.load.processes, self.load.memory, self.load.resident) = (processes, memory, resident);
        if now - then > MOMENT {
            let processors = available_parallelism().map_or(1, usize::from) as f32;
            // A process nobody waited for takes its time with it: the total can go down.
            let share = busy.saturating_sub(before).as_secs_f32() / (now - then).as_secs_f32() / processors;
            // One decimal is all a screen shows.
            self.load.cpu_percent = (share * 1000.0).round() / 10.0;
            self.measured = (now, busy);
        }
        self.load
    }

    /// What it was seen to move on the disks and over the network.
    pub fn traffic(&mut self, moved: Moved) -> [Option<Traffic>; 2] {
        let now = Instant::now();
        [self.disk.take(moved.disk, now), self.network.take(moved.network, now)]
    }

    pub fn write(&mut self, at: u64, bytes: Bytes) {
        let known = self.status.received.saturating_sub(at).min(bytes.len() as u64) as usize;
        let new = bytes.slice(known..);
        self.status.received += new.len() as u64;
        if let Some(input) = &self.input {
            let _ = input.send(new);
        }
    }

    /// What it wrote from `from` on, in the pieces it came in.
    pub fn since(&self, from: u64) -> Vec<(u64, Bytes)> {
        let mut at = self.unread_from;
        let mut pieces = vec![];
        for piece in &self.unread {
            let end = at + piece.len() as u64;
            if end > from {
                let skip = from.saturating_sub(at);
                pieces.push((at + skip, piece.slice(skip as usize..)));
            }
            at = end;
        }
        pieces
    }

    pub fn forget(&mut self, upto: u64) {
        while let Some(piece) = self.unread.front() {
            let end = self.unread_from + piece.len() as u64;
            if end > upto {
                return;
            }
            self.room.add_permits(piece.len());
            self.unread_from = end;
            self.unread.pop_front();
        }
    }
}

/// Passes on what a pipe says, as it comes. `room` is what may be in flight before the writer has to wait.
pub async fn follow(
    mut pipe: impl AsyncRead + Unpin,
    events: mpsc::Sender<Event>,
    room: Arc<Semaphore>,
    event: impl Fn(Bytes, OwnedSemaphorePermit) -> Event,
) {
    let mut buffer = vec![0; 64 << 10];
    while let Ok(count @ 1..) = pipe.read(&mut buffer).await {
        // The semaphore closes only with the host.
        let Ok(taken) = room.clone().acquire_many_owned(count as u32).await else { return };
        if events.send(event(Bytes::copy_from_slice(&buffer[..count]), taken)).await.is_err() {
            return;
        }
    }
}

/// The same for its output, whose room [`Child::forget`] gives back.
pub async fn hear(pipe: impl AsyncRead + Unpin, events: mpsc::Sender<Event>, room: Arc<Semaphore>, child: ChildId) {
    let wrote = |bytes, room: OwnedSemaphorePermit| {
        room.forget();
        Event::Wrote(child, bytes)
    };
    follow(pipe, events.clone(), room, wrote).await;
    tokio::spawn(async move {
        sleep(ENDS).await;
        let _ = events.send(Event::Hushed(child)).await;
    });
}

pub async fn feed(mut pipe: impl AsyncWrite + Unpin, mut pending: mpsc::UnboundedReceiver<Bytes>) {
    while let Some(bytes) = pending.recv().await {
        if pipe.write_all(&bytes).await.is_err() || pipe.flush().await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program that says what is wrong without an end waits once nobody takes it, and holds no memory of the host.
    #[tokio::test]
    async fn errors_that_nobody_takes_stay_with_the_child() {
        let (events, mut inbox) = mpsc::channel(1000);
        let room = Arc::new(Semaphore::new(1 << 20));
        tokio::spawn(follow(tokio::io::repeat(b'x'), events, room.clone(), |bytes, room| {
            Event::Errors(1, bytes, room)
        }));
        let mut held = vec![];
        for _ in 0..16 {
            held.extend(inbox.recv().await);
        }
        assert_eq!((room.available_permits(), inbox.try_recv().is_err()), (0, true));
        held.pop();
        assert!(inbox.recv().await.is_some(), "it goes on where there is room");
    }
}
