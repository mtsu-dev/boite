//! The host process. One task per pipe, and one loop that owns every child.

use crate::{
    frame::{self, ChildId, Exit, News, Order, Spec, Status, VERSION},
    os,
};
use anyhow::{Result, ensure};
use bytes::Bytes;
use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    process::{ChildStdin, Command},
    sync::{Semaphore, mpsc},
};

/// Output a child may be ahead of the core by. Beyond it the child waits, as it would on a slow terminal.
pub const AHEAD: usize = 32 << 20;
/// How long a child has to end by itself when the host is told to stop.
const GRACE: Duration = Duration::from_secs(2);

/// Serves the core of the data folder `dir`. Ends when it is told to, or once there is no core and nothing to tell one.
pub async fn run(dir: &Path) -> Result<()> {
    let mut listener = os::Listener::bind(dir)?;
    let (events, mut inbox) = mpsc::channel(64);
    let mut host = Host { children: HashMap::new(), core: None, cores: 0, stopping: false, events };
    // The core that started it is waiting to connect.
    host.connect(tokio::time::timeout(Duration::from_secs(10), listener.accept()).await??);
    while host.is_needed() {
        tokio::select! {
            core = listener.accept() => host.connect(core?),
            Some(event) = inbox.recv() => match event {
                Event::Order(order, body) => host.obey(order, body),
                Event::Left(core) if core == host.cores => host.core = None,
                Event::Left(_) => {}
                Event::Wrote(child, bytes) => host.wrote(child, bytes),
                Event::Errors(child, bytes) => host.tell(News::Errors { child }, bytes),
                Event::Exited(child, exit) => host.exited(child, exit),
            },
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
    stopping: bool,
    events: mpsc::Sender<Event>,
}

struct Child {
    status: Status,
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
            Order::Stop => {
                self.stopping = true;
                self.children
                    .values()
                    .filter(|child| child.is_running())
                    .for_each(|child| os::kill(child.status.pid, GRACE));
            }
            Order::Write { child, .. }
            | Order::CloseInput { child }
            | Order::Read { child, .. }
            | Order::Ack { child, .. }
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
                    Order::Kill { grace, .. } => os::kill(running.status.pid, Duration::from_millis(grace)),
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

    fn spawn(&mut self, id: ChildId, spec: &Spec) -> Result<u32> {
        ensure!(!self.stopping, "Boite is closing");
        let mut command = Command::new(&spec.program);
        command.args(&spec.args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        if !spec.cwd.is_empty() {
            command.current_dir(&spec.cwd);
        }
        for (name, value) in &spec.env {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
        os::own_group(&mut command);
        let mut process = command.spawn()?;
        let pid = process.id().unwrap_or_default();

        let (input, pending) = mpsc::unbounded_channel();
        tokio::spawn(feed(process.stdin.take().expect("piped"), pending));
        let room = Arc::new(Semaphore::new(AHEAD));
        let output = tokio::spawn(follow(
            process.stdout.take().expect("piped"),
            self.events.clone(),
            Some(room.clone()),
            move |bytes| Event::Wrote(id, bytes),
        ));
        let errors =
            tokio::spawn(follow(process.stderr.take().expect("piped"), self.events.clone(), None, move |bytes| {
                Event::Errors(id, bytes)
            }));
        let events = self.events.clone();
        tokio::spawn(async move {
            let exit = process.wait().await.map(os::exit).unwrap_or_default();
            // A grandchild that kept the pipe open must not hide that the agent ended.
            let drained = async { drop((output.await, errors.await)) };
            let _ = tokio::time::timeout(Duration::from_secs(2), drained).await;
            let _ = events.send(Event::Exited(id, exit)).await;
        });

        let status = Status { child: id, pid, received: 0, wrote: 0, closed: false, exit: None };
        self.children.insert(
            id,
            Child { status, input: Some(input), unread: VecDeque::new(), unread_from: 0, room, followed: true },
        );
        Ok(pid)
    }

    fn wrote(&mut self, id: ChildId, bytes: Bytes) {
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
        if child.followed {
            self.tell(News::Exited { child: id, exit }, Bytes::new());
        }
    }
}

impl Child {
    fn is_running(&self) -> bool {
        self.status.exit.is_none()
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

async fn feed(mut pipe: ChildStdin, mut pending: mpsc::UnboundedReceiver<Bytes>) {
    while let Some(bytes) = pending.recv().await {
        if pipe.write_all(&bytes).await.is_err() {
            return;
        }
    }
}
