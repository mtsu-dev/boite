//! The host process. One task per pipe, and one loop that owns every child.

mod child;

use crate::{
    frame::{self, ChildId, Exit, Load, Measure, News, Order, Process, Spec, Status, VERSION},
    os::{self, Group, Started, Table, Usage},
    remove_folder,
};
use anyhow::{Result, ensure};
use bytes::Bytes;
use child::{Child, feed, follow};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    env, fs, mem,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    process::Command,
    sync::{OwnedSemaphorePermit, Semaphore, mpsc},
    task::spawn_blocking,
    time::sleep_until,
};

/// Output a child may be ahead of the core by. Beyond it the child waits, as it would on a slow terminal.
pub const AHEAD: usize = 32 << 20;
/// The same for its errors, which nobody acknowledges: these are on their way to the core.
const ASIDE: usize = 1 << 20;
/// How long a child has to end by itself when the host is told to stop.
const GRACE: Duration = Duration::from_secs(2);
/// How long children go on with nothing to say and no core to say it to. `BOITE_HOST_ALONE` gives another number of
/// seconds.
const ALONE: Duration = Duration::from_secs(60 * 60);

/// Serves the core of the data folder `dir`. Ends when it is told to, once there is no core and nothing to tell one, or
/// when it is left [`ALONE`].
pub async fn run(dir: &Path) -> Result<()> {
    let mut listener = os::Listener::bind(dir)?;
    let mut orphans = os::Orphans::adopt()?;
    let (events, mut inbox) = mpsc::channel(64);
    let alone = env::var("BOITE_HOST_ALONE").ok().and_then(|seconds| Some(Duration::from_secs(seconds.parse().ok()?)));
    let alone = alone.unwrap_or(ALONE);
    let last = Instant::now();
    let mut host =
        Host { children: HashMap::new(), swept: HashSet::new(), core: None, cores: 0, last, stopping: false, events };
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
                Event::Errors(child, bytes, room) => host.send(News::Errors { child }, bytes, Some(room)),
                Event::Measured(seen) => host.measured(seen),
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
    /// With the room it takes until the core has it.
    Errors(ChildId, Bytes, OwnedSemaphorePermit),
    /// What each child uses together, and its processes where they were asked for.
    Measured(Vec<(ChildId, Option<Usage>, Vec<Process>)>),
    Exited(ChildId, Exit),
}

/// News for the core with its body, and the room it takes until it is sent.
type Letter = (News, Bytes, Option<OwnedSemaphorePermit>);

/// The folder where a program unpacks, removed once this is dropped.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let folder = mem::take(&mut self.0);
        spawn_blocking(move || remove_folder(&folder));
    }
}

struct Host {
    children: HashMap<ChildId, Child>,
    /// The folders that hold those of the programs that unpack, once nothing old is left in them.
    swept: HashSet<PathBuf>,
    core: Option<mpsc::UnboundedSender<Letter>>,
    /// How many cores connected. The last one is the one that counts.
    cores: u64,
    /// When there was a core for the last time, or a child wrote.
    last: Instant,
    stopping: bool,
    events: mpsc::Sender<Event>,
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
        let (news, mut outbox) = mpsc::unbounded_channel::<Letter>();
        tokio::spawn(async move {
            while let Some((news, body, _room)) = outbox.recv().await {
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
        self.send(news, body, None);
    }

    fn send(&self, news: News, body: Bytes, room: Option<OwnedSemaphorePermit>) {
        if let Some(core) = &self.core {
            // A core that went away hears about it when it comes back: nothing here depends on this send.
            let _ = core.send((news, body, room));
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
            Order::Measure { inside } => self.measure(inside),
            Order::Read { child, from } => self.read(child, from),
            Order::Write { child, at } => self.with(child, |child| child.write(at, body)),
            Order::CloseInput { child } => self.with(child, |child| {
                child.input = None;
                child.status.closed = true;
            }),
            Order::Ack { child, upto } => self.with(child, |child| child.forget(upto)),
            Order::Resize { child, size } => self.with(child, |child| {
                // One whose terminal is already gone has no size any more.
                let _ = child.screen.as_ref().map(|screen| screen.resize(size));
            }),
            Order::End { child, pid, since } => self.with(child, |child| {
                let group = child.group.clone();
                spawn_blocking(move || group.end_one(pid, since));
            }),
            Order::Kill { child, grace } => self.with(child, |child| child.group.kill(Duration::from_millis(grace))),
        }
    }

    /// A child that was forgotten since the core gave the order needs nothing done.
    fn with(&mut self, child: ChildId, act: impl FnOnce(&mut Child)) {
        if let Some(child) = self.children.get_mut(&child) {
            act(child);
        }
    }

    /// Tells what a child wrote from there on, and whatever it writes from now on.
    fn read(&mut self, child: ChildId, from: u64) {
        let Some(running) = self.children.get_mut(&child) else {
            return self.tell(News::Failed { child, error: "it is gone".into() }, Bytes::new());
        };
        running.followed = true;
        let (pieces, Status { exit, received, .. }) = (running.since(from), running.status);
        for (at, piece) in pieces {
            self.tell(News::Output { child, at, received }, piece);
        }
        if let Some(exit) = exit {
            self.tell(News::Exited { child, exit }, Bytes::new());
        }
    }

    fn stop(&mut self) {
        self.stopping = true;
        self.running().for_each(|child| child.group.kill(GRACE));
    }

    fn spawn(&mut self, id: ChildId, spec: &Spec) -> Result<u32> {
        ensure!(!self.stopping, "Boite is closing");
        let own = if spec.program.is_empty() { env::current_exe()? } else { spec.program.clone().into() };
        let mut command = Command::new(own);
        command.args(&spec.args);
        if !spec.cwd.is_empty() {
            command.current_dir(&spec.cwd);
        }
        if spec.alone {
            command.env_clear();
        }
        for (name, value) in &spec.env {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
        let scratch =
            spec.scratch.as_deref().map(|folder| self.scratch(Path::new(folder), &mut command)).transpose()?;
        let Started { pid, group, input: pipe, output, errors, screen, exit } = match spec.terminal {
            Some(size) => os::open(command, size, spec.memory)?,
            None => os::spawn(command, spec.memory)?,
        };
        let group = Arc::new(group);

        let (input, pending) = mpsc::unbounded_channel();
        tokio::spawn(feed(pipe, pending));
        let room = Arc::new(Semaphore::new(AHEAD));
        let wrote = move |bytes, room: OwnedSemaphorePermit| {
            // Given back by `Child::forget`.
            room.forget();
            Event::Wrote(id, bytes)
        };
        let output = tokio::spawn(follow(output, self.events.clone(), room.clone(), wrote));
        let failed = move |bytes, room| Event::Errors(id, bytes, room);
        let aside = Arc::new(Semaphore::new(ASIDE));
        let errors = errors.map(|errors| tokio::spawn(follow(errors, self.events.clone(), aside, failed)));
        let (events, left) = (self.events.clone(), group.clone());
        tokio::spawn(async move {
            let exit = exit.await;
            // What it started ends with it, and lets go of its pipes.
            let _ = spawn_blocking(move || left.end()).await;
            let drained = async {
                let _ = output.await;
                if let Some(errors) = errors {
                    let _ = errors.await;
                }
            };
            let _ = tokio::time::timeout(Duration::from_secs(2), drained).await;
            let _ = events.send(Event::Exited(id, exit)).await;
            // Nobody waits for it: it can hold more than a gigabyte.
            drop(scratch);
        });

        let status = Status { child: id, pid, received: 0, wrote: 0, closed: false, exit: None };
        self.children.insert(
            id,
            Child {
                status,
                group,
                screen,
                since: SystemTime::now(),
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

    /// Makes the folder where a program unpacks. What is beside it was left by a host that did not see its end.
    fn scratch(&mut self, folder: &Path, command: &mut Command) -> Result<Scratch> {
        let all = folder.parent().unwrap_or(folder);
        if self.swept.insert(all.into()) {
            let left = fs::read_dir(all).into_iter().flatten().flatten();
            left.for_each(|left| drop(Scratch(left.path())));
        }
        fs::create_dir_all(folder)?;
        for name in ["TMPDIR", "TEMP", "TMP"] {
            command.env(name, folder);
        }
        Ok(Scratch(folder.into()))
    }

    /// Looks at every process there is, which takes a while: no child waits for it.
    fn measure(&self, inside: Vec<ChildId>) {
        let running = self.children.iter().filter(|(_, child)| child.is_running());
        let groups: Vec<_> = running.map(|(id, child)| (*id, child.group.clone())).collect();
        let events = self.events.clone();
        spawn_blocking(move || {
            let table = Table::read();
            let look = |(id, group): (ChildId, Arc<Group>)| {
                let inside = if inside.contains(&id) { group.inside(&table) } else { vec![] };
                (id, group.usage(&table), inside)
            };
            let _ = events.blocking_send(Event::Measured(groups.into_iter().map(look).collect()));
        });
    }

    fn measured(&mut self, seen: Vec<(ChildId, Option<Usage>, Vec<Process>)>) {
        let measure = |(id, usage, inside)| {
            let child = self.children.get_mut(&id).filter(|child| child.is_running())?;
            let load = child.load(usage?);
            let since = child.since.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
            Some(Measure { child: id, pid: child.status.pid, since, load, inside })
        };
        let children = seen.into_iter().filter_map(measure).collect();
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
