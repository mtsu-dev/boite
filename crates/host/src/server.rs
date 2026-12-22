//! The host process. One task per pipe, and one loop that owns every child.

use crate::{
    frame::{self, ChildId, Exit, Load, Measure, News, Order, Spec, Status, VERSION},
    os::{self, Group, Screen, Started, Table, Usage},
};
use anyhow::{Result, ensure};
use bytes::Bytes;
use std::{
    collections::{HashMap, VecDeque},
    env,
    path::Path,
    sync::Arc,
    thread::available_parallelism,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    process::Command,
    sync::{Semaphore, mpsc},
    time::sleep_until,
};

/// Output a child may be ahead of the core by. Beyond it the child waits, as it would on a slow terminal.
pub const AHEAD: usize = 32 << 20;
/// How long a child has to end by itself when the host is told to stop.
const GRACE: Duration = Duration::from_secs(2);
/// How long children go on with nothing to say and no core to say it to. `BOITE_HOST_ALONE` gives another number of
/// seconds.
const ALONE: Duration = Duration::from_secs(60 * 60);
/// A share of the processor over less than this says nothing: the last one stands.
const MOMENT: Duration = Duration::from_millis(400);

/// Serves the core of the data folder `dir`. Ends when it is told to, once there is no core and nothing to tell one, or
/// when it is left [`ALONE`].
pub async fn run(dir: &Path) -> Result<()> {
    let mut listener = os::Listener::bind(dir)?;
    let mut orphans = os::Orphans::adopt()?;
    let (events, mut inbox) = mpsc::channel(64);
    let alone = env::var("BOITE_HOST_ALONE").ok().and_then(|seconds| Some(Duration::from_secs(seconds.parse().ok()?)));
    let alone = alone.unwrap_or(ALONE);
    let last = Instant::now();
    let mut host = Host { children: HashMap::new(), core: None, cores: 0, last, stopping: false, events };
    // The core that started it is waiting to connect.
    host.connect(tokio::time::timeout(Duration::from_secs(10), listener.accept()).await??);
    while host.is_needed() {
        tokio::select! {
            core = listener.accept() => host.connect(core?),
            () = orphans.ended() => orphans.bury(&host.running().map(|child| child.status.pid).collect::<Vec<_>>()),
            Some(event) = inbox.recv() => match event {
                Event::Order(order, body) => host.obey(order, body),
                Event::Left(core) if core == host.cores => (host.core, host.last) = (None, Instant::now()),
                Event::Left(_) => {}
                Event::Wrote(child, bytes) => host.wrote(child, bytes),
                Event::Errors(child, bytes) => host.tell(News::Errors { child }, bytes),
                Event::Exited(child, exit) => host.exited(child, exit),
            },
            () = sleep_until((host.last + alone).into()), if host.core.is_none() && !host.stopping => host.stop(),
        }
    }
    Ok(())
}

/// What the tasks tell the loop.
enum Event {
    Order(Order, Bytes),
    /// The core of that number closed its connection.
    Left(u64),
    Wrote(ChildId, Bytes),
    Errors(ChildId, Bytes),
    Exited(ChildId, Exit),
}

struct Host {
    children: HashMap<ChildId, Child>,
    core: Option<mpsc::UnboundedSender<(News, Bytes)>>,
    /// How many cores connected. The last one is the one that counts.
    cores: u64,
    /// When there was a core for the last time, or a child wrote.
    last: Instant,
    stopping: bool,
    events: mpsc::Sender<Event>,
}

struct Child {
    status: Status,
    group: Arc<Group>,
    screen: Option<Screen>,
    since: SystemTime,
    memory: Option<u64>,
    load: Load,
    /// When it was measured, and how long it had kept a processor by then.
    measured: (Instant, Duration),
    input: Option<mpsc::UnboundedSender<Bytes>>,
    /// What it wrote and the core has not acknowledged, oldest first.
    unread: VecDeque<Bytes>,
    unread_from: u64,
    room: Arc<Semaphore>,
    /// Whether the connected core asked for its output.
    followed: bool,
}

impl Host {
    fn is_needed(&self) -> bool {
        // A child that ended has a last word for the next core, until a core forgets it.
        let children = self.children.values().any(|child| child.is_running() || !self.stopping);
        children || self.core.is_some() && !self.stopping
    }

    fn running(&self) -> impl Iterator<Item = &Child> {
        self.children.values().filter(|child| child.is_running())
    }

    /// A core connected. It replaces the one before it, which is gone or going.
    fn connect(&mut self, stream: impl AsyncRead + AsyncWrite + Send + 'static) {
        let (mut from, mut to) = tokio::io::split(stream);
        let (news, mut outbox) = mpsc::unbounded_channel::<(News, Bytes)>();
        tokio::spawn(async move {
            while let Some((news, body)) = outbox.recv().await {
                if frame::write(&mut to, &news, &body).await.is_err() {
                    return;
                }
            }
        });
        self.cores += 1;
        let (number, events) = (self.cores, self.events.clone());
        tokio::spawn(async move {
            while let Ok(Some((order, body))) = frame::read(&mut from).await {
                if events.send(Event::Order(order, body)).await.is_err() {
                    return;
                }
            }
            let _ = events.send(Event::Left(number)).await;
        });
        self.children.values_mut().for_each(|child| child.followed = false);
        self.core = Some(news);
    }

    fn tell(&self, news: News, body: Bytes) {
        if let Some(core) = &self.core {
            // A core that went away hears about it when it comes back: nothing here depends on this send.
            let _ = core.send((news, body));
        }
    }

    fn obey(&mut self, order: Order, body: Bytes) {
        match order {
            Order::Hello { .. } => {
                let children = self.children.values().map(|child| child.status).collect();
                self.tell(News::Hello { version: VERSION, children }, Bytes::new());
            }
            Order::Spawn { child, spec } => {
                let news = match self.spawn(child, &spec) {
                    Ok(pid) => News::Started { child, pid },
                    Err(error) => News::Failed { child, error: format!("{}: {error:#}", spec.program) },
                };
                self.tell(news, Bytes::new());
            }
            Order::Forget { child } => drop(self.children.remove(&child)),
            Order::Stop => self.stop(),
            Order::Measure => self.measure(),
            Order::Write { child, .. }
            | Order::CloseInput { child }
            | Order::Read { child, .. }
            | Order::Ack { child, .. }
            | Order::Resize { child, .. }
            | Order::Kill { child, .. } => {
                let Some(running) = self.children.get_mut(&child) else {
                    if let Order::Read { .. } = order {
                        self.tell(News::Failed { child, error: "it is gone".into() }, Bytes::new());
                    }
                    return;
                };
                match order {
                    Order::Write { at, .. } => running.write(at, body),
                    Order::CloseInput { .. } => {
                        running.input = None;
                        running.status.closed = true;
                    }
                    Order::Ack { upto, .. } => running.forget(upto),
                    Order::Resize { size, .. } => {
                        // One whose terminal is already gone has no size any more.
                        let _ = running.screen.as_ref().map(|screen| screen.resize(size));
                    }
                    Order::Kill { grace, .. } => running.group.kill(Duration::from_millis(grace)),
                    _ => {
                        let Order::Read { from, .. } = order else { return };
                        running.followed = true;
                        let (pieces, Status { exit, received, .. }) = (running.since(from), running.status);
                        for (at, piece) in pieces {
                            self.tell(News::Output { child, at, received }, piece);
                        }
                        if let Some(exit) = exit {
                            self.tell(News::Exited { child, exit }, Bytes::new());
                        }
                    }
                }
            }
        }
    }

    fn stop(&mut self) {
        self.stopping = true;
        self.running().for_each(|child| child.group.kill(GRACE));
    }

    fn spawn(&mut self, id: ChildId, spec: &Spec) -> Result<u32> {
        ensure!(!self.stopping, "Boite is closing");
        let mut command = Command::new(&spec.program);
        command.args(&spec.args);
        if !spec.cwd.is_empty() {
            command.current_dir(&spec.cwd);
        }
        for (name, value) in &spec.env {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
        let Started { pid, group, input: pipe, output, errors, screen, exit } = match spec.terminal {
            Some(size) => os::open(command, size, spec.memory)?,
            None => os::spawn(command, spec.memory)?,
        };
        let group = Arc::new(group);

        let (input, pending) = mpsc::unbounded_channel();
        tokio::spawn(feed(pipe, pending));
        let room = Arc::new(Semaphore::new(AHEAD));
        let wrote = move |bytes| Event::Wrote(id, bytes);
        let output = tokio::spawn(follow(output, self.events.clone(), Some(room.clone()), wrote));
        let failed = move |bytes| Event::Errors(id, bytes);
        let errors = errors.map(|errors| tokio::spawn(follow(errors, self.events.clone(), None, failed)));
        let (events, left) = (self.events.clone(), group.clone());
        tokio::spawn(async move {
            let exit = exit.await;
            // What it started ends with it, and lets go of its pipes.
            left.end();
            let drained = async {
                let _ = output.await;
                if let Some(errors) = errors {
                    let _ = errors.await;
                }
            };
            let _ = tokio::time::timeout(Duration::from_secs(2), drained).await;
            let _ = events.send(Event::Exited(id, exit)).await;
        });

        let status = Status { child: id, pid, received: 0, wrote: 0, closed: false, exit: None };
        self.children.insert(
            id,
            Child {
                status,
                group,
                screen,
                since: SystemTime::now(),
                memory: spec.memory,
                load: Load::default(),
                measured: (Instant::now(), Duration::ZERO),
                input: Some(input),
                unread: VecDeque::new(),
                unread_from: 0,
                room,
                followed: true,
            },
        );
        Ok(pid)
    }

    fn measure(&mut self) {
        let table = Table::read();
        let mut children = vec![];
        let mut greedy = vec![];
        for (id, child) in self.children.iter_mut().filter(|(_, child)| child.is_running()) {
            let Some(load) = child.measure(&table) else { continue };
            let since = child.since.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
            children.push(Measure { child: *id, pid: child.status.pid, since, load });
            // Once is enough: it ends.
            if let Some(most) = child.memory.take_if(|most| load.memory > *most) {
                child.group.kill(Duration::ZERO);
                greedy.push((*id, format!("It used more than the {} MB of memory one agent may have.", most >> 20)));
            }
        }
        for (child, why) in greedy {
            self.tell(News::Errors { child }, why.into());
        }
        self.tell(News::Measured { children }, Bytes::new());
    }

    fn wrote(&mut self, id: ChildId, bytes: Bytes) {
        self.last = Instant::now();
        let Some(child) = self.children.get_mut(&id) else { return };
        let Status { wrote: at, received, .. } = child.status;
        child.status.wrote += bytes.len() as u64;
        child.unread.push_back(bytes.clone());
        if child.followed {
            self.tell(News::Output { child: id, at, received }, bytes);
        }
    }

    fn exited(&mut self, id: ChildId, exit: Exit) {
        let Some(child) = self.children.get_mut(&id) else { return };
        child.status.exit = Some(exit);
        child.input = None;
        child.screen = None;
        if child.followed {
            self.tell(News::Exited { child: id, exit }, Bytes::new());
        }
    }
}

impl Child {
    fn is_running(&self) -> bool {
        self.status.exit.is_none()
    }

    fn measure(&mut self, table: &Table) -> Option<Load> {
        let (now, (then, before)) = (Instant::now(), self.measured);
        if now - then > MOMENT {
            let Usage { processes, busy, memory } = self.group.usage(table)?;
            let processors = available_parallelism().map_or(1, usize::from) as f32;
            // A process nobody waited for takes its time with it: the total can go down.
            let share = busy.saturating_sub(before).as_secs_f32() / (now - then).as_secs_f32() / processors;
            // One decimal is all a screen shows.
            let cpu_percent = (share * 1000.0).round() / 10.0;
            self.load = Load { processes, cpu_percent, memory };
            self.measured = (now, busy);
        }
        Some(self.load)
    }

    fn write(&mut self, at: u64, bytes: Bytes) {
        let known = self.status.received.saturating_sub(at).min(bytes.len() as u64) as usize;
        let new = bytes.slice(known..);
        self.status.received += new.len() as u64;
        if let Some(input) = &self.input {
            let _ = input.send(new);
        }
    }

    /// What it wrote from `from` on, in the pieces it came in.
    fn since(&self, from: u64) -> Vec<(u64, Bytes)> {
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

    fn forget(&mut self, upto: u64) {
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
async fn follow(
    mut pipe: impl AsyncRead + Unpin,
    events: mpsc::Sender<Event>,
    room: Option<Arc<Semaphore>>,
    event: impl Fn(Bytes) -> Event,
) {
    let mut buffer = vec![0; 64 << 10];
    while let Ok(count @ 1..) = pipe.read(&mut buffer).await {
        if let Some(room) = &room {
            // Given back by `Child::forget`. The semaphore closes only with the host.
            let Ok(permit) = room.acquire_many(count as u32).await else { return };
            permit.forget();
        }
        if events.send(event(Bytes::copy_from_slice(&buffer[..count]))).await.is_err() {
            return;
        }
    }
}

async fn feed(mut pipe: impl AsyncWrite + Unpin, mut pending: mpsc::UnboundedReceiver<Bytes>) {
    while let Some(bytes) = pending.recv().await {
        if pipe.write_all(&bytes).await.is_err() || pipe.flush().await.is_err() {
            return;
        }
    }
}
