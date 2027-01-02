//! One child of the host: what it wrote that the core has not saved, and what it uses.

use super::{AHEAD, Event, GRACE, traffic::Watched};
use crate::{
    frame::{ChildId, Exit, Left, Load, Status, Traffic},
    os::{Group, Moved, Screen, Usage},
    task::{Task, spawn_blocking},
};
use bytes::Bytes;
use std::{
    collections::VecDeque,
    future,
    pin::pin,
    sync::Arc,
    thread::available_parallelism,
    time::{Duration, Instant, SystemTime},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, copy, sink},
    select,
    sync::{OwnedSemaphorePermit, Semaphore, mpsc, watch},
    time::{sleep, timeout},
};

/// How long an agent that closed its output has to end.
const ENDS: Duration = Duration::from_secs(1);
/// Why it is ended if it does not, for whoever reads how its turn went.
pub const MUTE: &[u8] = b"\nIt closed its output and went on without it, so Boite ended it.";

/// What a person reads in a terminal that took no more of what they typed.
pub const DEAF: &[u8] = b"\r\nBoite dropped what was typed here: nothing in this terminal reads it, and 32 MB wait \
    already.\r\n";

/// Something for the input of a child, and the room it takes until that has it.
pub type Fed = (Bytes, Option<OwnedSemaphorePermit>);

/// Ctrl+C, as a terminal sends it.
const INTERRUPT: &[u8] = b"\x03";

/// What still comes from a child that is over comes without a pause this long.
const PAUSE: Duration = Duration::from_millis(100);
/// No pipe holds more of what a child wrote before it ended.
const REST: usize = 1 << 20;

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
    pub input: Option<mpsc::UnboundedSender<Fed>>,
    /// What may be typed ahead of a terminal. Nothing that goes to a pipe may be lost, so there is none.
    pub typed: Option<Arc<Semaphore>>,
    /// Some of what was typed there is gone, and so is all that follows until what came before was read: a shell would
    /// run the two ends of a text without its middle.
    pub is_deaf: bool,
    /// How many pieces went to its input, and which of them was the last Ctrl+C.
    pub fed: u64,
    pub interrupt: watch::Sender<u64>,
    /// Whether it was told to end, and all that comes from it.
    pub ending: watch::Sender<bool>,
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

    /// A program that an agent started for itself is not one.
    fn is_talked_to(&self) -> bool {
        self.is_agent && self.status.received > 0
    }

    /// It is an agent that somebody talks to, and nobody hears it any more.
    pub fn is_mute(&self) -> bool {
        self.is_talked_to() && self.is_running() && !self.status.closed
    }

    /// Nothing more comes for it. An agent leaves then, and all that it still runs ends with it.
    pub fn close(&mut self) {
        let input = self.input.take();
        self.status.closed = true;
        if self.is_talked_to() {
            self.ending.send_replace(true);
            let group = self.group.clone();
            // It would be gone before it is known what it runs.
            spawn_blocking(move || {
                group.note();
                drop(input);
            });
        }
    }

    /// Asks it to end, and ends it if it has not after `grace`. Where nothing can be asked, an agent may be leaving by
    /// itself once its input ended, and all else ends at once: a person who closes a terminal waits for that.
    pub fn kill(&self, grace: Duration) -> Task<()> {
        self.ending.send_replace(true);
        let (group, is_leaving) = (self.group.clone(), self.is_talked_to() && self.status.closed);
        spawn_blocking(move || group.finish(grace, is_leaving))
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
        let Some(input) = &self.input else { return };
        let mut room = None;
        if let Some(typed) = &self.typed {
            if new == INTERRUPT {
                self.interrupt.send_replace(self.fed + 1);
            } else {
                let is_behind = self.is_deaf && typed.available_permits() < AHEAD;
                room = typed.clone().try_acquire_many_owned(new.len() as u32).ok().filter(|_| !is_behind);
                self.is_deaf = room.is_none();
                if self.is_deaf {
                    return;
                }
            }
        }
        self.fed += 1;
        let _ = input.send((new, room));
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

/// Passes on what a pipe says, as it comes. `room` is what may be in flight before the writer has to wait. Once the
/// child is `over`, only what it had written still counts.
pub async fn follow(
    mut pipe: impl AsyncRead + Send + Unpin + 'static,
    events: mpsc::Sender<Event>,
    room: Arc<Semaphore>,
    mut over: watch::Receiver<bool>,
    event: impl Fn(Bytes, OwnedSemaphorePermit) -> Event,
) {
    let (mut buffer, mut rest) = (vec![0; 64 << 10], REST);
    while rest > 0 {
        let count = select! {
            biased;
            read = pipe.read(&mut buffer) => match read {
                Ok(count @ 1..) => count,
                _ => return,
            },
            () = async { is(&mut over).await; sleep(PAUSE).await } => break,
        };
        if *over.borrow() {
            rest = rest.saturating_sub(count);
        }
        // The semaphore closes only with the host.
        let Ok(taken) = room.clone().acquire_many_owned(count as u32).await else { return };
        if events.send(event(Bytes::copy_from_slice(&buffer[..count]), taken)).await.is_err() {
            return;
        }
    }
    // What it left running would die of an output that nobody holds.
    crate::task::spawn(async move { copy(&mut pipe, &mut sink()).await });
}

/// Waits until it is so.
async fn is(told: &mut watch::Receiver<bool>) {
    drop(told.wait_for(|told| *told).await);
}

/// The same for its output, whose room [`Child::forget`] gives back.
pub async fn hear(
    pipe: impl AsyncRead + Send + Unpin + 'static,
    events: mpsc::Sender<Event>,
    room: Arc<Semaphore>,
    over: watch::Receiver<bool>,
    child: ChildId,
) {
    let wrote = |bytes, room: OwnedSemaphorePermit| {
        room.forget();
        Event::Wrote(child, bytes)
    };
    follow(pipe, events.clone(), room, over, wrote).await;
    crate::task::spawn(async move {
        sleep(ENDS).await;
        let _ = events.send(Event::Hushed(child)).await;
    });
}

/// Waits for the end of a child and for the last of what it wrote. What is to end with it is gone by then.
pub async fn ended(
    exit: impl Future<Output = Exit>,
    read: impl Future<Output = ()>,
    over: watch::Sender<bool>,
    (group, left): (Arc<Group>, Left),
    mut ending: watch::Receiver<bool>,
) -> Exit {
    let exit = exit.await;
    let mut read = pin!(read);
    let mut is_read = false;
    if left == Left::IsWaitedFor {
        select! {
            () = &mut read => is_read = true,
            () = is(&mut ending) => {}
        }
    }
    let is_told = *ending.borrow();
    if is_told || left == Left::Ends {
        let ends = move || if is_told { group.finish(GRACE, false) } else { group.end() };
        let _ = spawn_blocking(ends).await;
    }
    over.send_replace(true);
    if !is_read {
        let _ = timeout(Duration::from_secs(2), read).await;
    }
    exit
}

///
/// A Ctrl+C takes along what was typed before it and nobody has read, as the system does with what it holds itself: in
/// a terminal whose program reads nothing it would wait behind all of that for ever. `interrupts` has the system do so,
/// and says whether Ctrl+C is more than a letter there.
pub async fn feed(
    mut pipe: impl AsyncWrite + Unpin,
    mut pending: mpsc::UnboundedReceiver<Fed>,
    mut interrupt: watch::Receiver<u64>,
    interrupts: impl Fn() -> bool,
) {
    let mut at = 0;
    while let Some((bytes, _room)) = pending.recv().await {
        at += 1;
        if bytes == INTERRUPT && *interrupt.borrow() >= at {
            interrupts();
        }
        let is_taken = async {
            while *interrupt.borrow_and_update() <= at || !interrupts() {
                if interrupt.changed().await.is_err() {
                    return future::pending().await;
                }
            }
        };
        let write = async {
            pipe.write_all(&bytes).await?;
            pipe.flush().await
        };
        select! {
            biased;
            () = is_taken => {}
            written = write => if written.is_err() { return },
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
        let (_goes_on, over) = watch::channel(false);
        crate::task::spawn(follow(tokio::io::repeat(b'x'), events, room.clone(), over, |bytes, room| {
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
