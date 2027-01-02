//! The host process. One task per pipe, and one loop that owns every child.

mod child;
mod traffic;

use crate::{
    frame::{self, ChildId, Exit, Load, Measure, News, Order, Process, Spec, Status, VERSION},
    os::{self, Group, Moved, Started, Table, Usage},
    remove_folder,
    task::{Task, spawn_blocking},
};
use anyhow::{Result, ensure};
use bytes::Bytes;
use child::{Child, DEAF, MUTE, ended, feed, follow, hear};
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
    sync::{OwnedSemaphorePermit, Semaphore, mpsc, watch},
    time::sleep_until,
};
pub use traffic::Counts;
use traffic::Watched;

/// Output a child may be ahead of the core by. Beyond it the child waits, as it would on a slow terminal. What is typed
/// into a terminal may be as far ahead of what runs there.
pub const AHEAD: usize = 32 << 20;
/// The same for its errors, which nobody acknowledges: these are on their way to the core.
const ASIDE: usize = 1 << 20;
/// How long a child has to end by itself when the host is told to stop.
const GRACE: Duration = Duration::from_secs(2);
/// How long the host waits for them in all. Not even a kill ends one that waits for a folder on a machine that is gone.
const LAST: Duration = Duration::from_secs(6);
/// How long children go on with nothing to say and no core to say it to. `BOITE_HOST_ALONE` gives another number of
/// seconds. `BOITE_KEEPER=0` gives none: a person who sets it wants nothing to outlive its core.
const ALONE: Duration = Duration::from_secs(60 * 60);

/// Serves the core of the data folder `dir`. Ends when it is told to, once there is no core and nothing to tell one, or
/// when it is left [`ALONE`].
pub async fn run(dir: &Path) -> Result<()> {
    let mut listener = os::Listener::bind(dir)?;
    let mut orphans = os::Orphans::adopt()?;
    let (events, mut inbox) = mpsc::channel(64);
    let keeps = env::var_os("BOITE_KEEPER").is_none_or(|set| set != "0");
    let alone = if keeps { env::var("BOITE_HOST_ALONE").ok() } else { Some("0".into()) };
    let alone = alone.and_then(|seconds| seconds.parse().ok()).map_or(ALONE, Duration::from_secs);
    // Without a limit: the keeper speaks from this loop as well, which cannot wait for itself.
    let (tell, mut notes) = mpsc::unbounded_channel();
    let keeper = os::Keeper::new(move |news| drop(tell.send(news)))?;
    let last = Instant::now();
    let mut host = Host {
        children: HashMap::new(),
        left: vec![],
        ends: vec![],
        swept: HashSet::new(),
        core: None,
        cores: 0,
        last,
        stopped: None,
        events,
        keeper,
    };
    // The core that started it is waiting to connect.
    host.connect(tokio::time::timeout(Duration::from_secs(10), listener.accept()).await??);
    while host.is_needed() {
        tokio::select! {
            // The next core waits for a host of its own.
            core = listener.accept(), if host.stopped.is_none() => host.connect(core?),
            () = orphans.ended() => orphans.bury(&host.running().map(|child| child.status.pid).collect::<Vec<_>>()),
            Some(news) = notes.recv() => host.tell(news, Bytes::new()),
            Some(event) = inbox.recv() => match event {
                Event::Order(order, body) => host.obey(order, body),
                Event::Left(core) if core == host.cores => (host.core, host.last) = (None, Instant::now()),
                Event::Left(_) => {}
                Event::Wrote(child, bytes) => host.wrote(child, bytes),
                Event::Errors(child, bytes, room) => host.send(News::Errors { child }, bytes, Some(room)),
                Event::Measured(seen) => host.measured(seen),
                Event::Hushed(child) => host.hushed(child),
                Event::Exited(child, exit) => host.exited(child, exit),
            },
            () = sleep_until((host.last + alone).into()), if host.core.is_none() && host.stopped.is_none() => host.stop(),
            () = sleep_until((host.stopped.unwrap_or(host.last) + LAST).into()), if host.stopped.is_some() => break,
        }
    }
    host.clear();
    // The runtime drops what it has not begun when it goes.
    for end in host.ends {
        let _ = end.await;
    }
    host.keeper.end();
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
    Measured(Vec<Seen>),
    /// It closed its output a while ago.
    Hushed(ChildId),
    Exited(ChildId, Exit),
}

/// What a child uses together, with its processes and what they moved where that was asked for.
struct Seen {
    child: ChildId,
    usage: Option<Usage>,
    inside: Vec<Process>,
    moved: Option<Moved>,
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
    /// What those that are forgotten left running.
    left: Vec<Arc<Group>>,
    /// What ends all that is there, once the host was told to stop.
    ends: Vec<Task<()>>,
    /// The folders that hold those of the programs that unpack, once nothing old is left in them.
    swept: HashSet<PathBuf>,
    core: Option<mpsc::UnboundedSender<Letter>>,
    /// How many cores connected. The last one is the one that counts.
    cores: u64,
    /// When there was a core for the last time, or a child wrote.
    last: Instant,
    /// When it was told to stop.
    stopped: Option<Instant>,
    events: mpsc::Sender<Event>,
    keeper: os::Keeper,
}

impl Host {
    fn is_needed(&self) -> bool {
        // A child that ended has a last word for the next core, until a core forgets it.
        let goes_on = self.stopped.is_none();
        self.children.values().any(|child| child.is_running() || goes_on)
            || goes_on && (self.core.is_some() || self.left.iter().any(|group| group.is_left()))
    }

    fn running(&self) -> impl Iterator<Item = &Child> {
        self.children.values().filter(|child| child.is_running())
    }

    /// A core connected. It replaces the one before it, which is gone or going.
    fn connect(&mut self, stream: impl AsyncRead + AsyncWrite + Send + 'static) {
        let (mut from, mut to) = tokio::io::split(stream);
        let (news, mut outbox) = mpsc::unbounded_channel::<Letter>();
        crate::task::spawn(async move {
            while let Some((news, body, _room)) = outbox.recv().await {
                if frame::write(&mut to, &news, &body).await.is_err() {
                    return;
                }
            }
        });
        self.cores += 1;
        let (number, events) = (self.cores, self.events.clone());
        crate::task::spawn(async move {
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
            Order::Forget { child } => {
                self.left.extend(self.children.remove(&child).map(|child| child.group));
                self.left.retain(|group| group.is_left());
            }
            Order::Stop => self.stop(),
            Order::Bound(bounds) => {
                self.keeper.hold(bounds);
                self.running().filter(|child| child.is_agent).for_each(|child| child.group.hold(bounds));
            }
            Order::Tidy { child } => self.with(child, |child| {
                let group = child.group.clone();
                spawn_blocking(move || group.tidy());
            }),
            Order::Measure { inside, traffic } => self.measure(inside, traffic),
            Order::Read { child, from } => self.read(child, from),
            Order::Write { child, at } => self.write(child, at, body),
            Order::CloseInput { child } => self.with(child, Child::close),
            Order::Ack { child, upto } => self.with(child, |child| child.forget(upto)),
            Order::Resize { child, size } => self.with(child, |child| {
                // One whose terminal is already gone has no size any more.
                let _ = child.screen.as_ref().map(|screen| screen.resize(size));
            }),
            Order::End { child, pid, since } => self.with(child, |child| {
                let group = child.group.clone();
                spawn_blocking(move || group.end_one(pid, since));
            }),
            Order::Kill { child, grace } => self.with(child, |child| {
                child.kill(Duration::from_millis(grace));
            }),
        }
    }

    /// A child that was forgotten since the core gave the order needs nothing done.
    fn with(&mut self, child: ChildId, act: impl FnOnce(&mut Child)) {
        if let Some(child) = self.children.get_mut(&child) {
            act(child);
        }
    }

    fn write(&mut self, id: ChildId, at: u64, bytes: Bytes) {
        let Some(child) = self.children.get_mut(&id) else { return };
        let was_deaf = child.is_deaf;
        child.write(at, bytes);
        if child.is_deaf && !was_deaf {
            self.tell(News::Errors { child: id }, Bytes::from_static(DEAF));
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
        self.stopped.get_or_insert_with(Instant::now);
        // One that is over may have left something.
        self.ends.extend(self.children.values().map(|child| child.kill(GRACE)));
        self.clear();
    }

    /// Nothing outlives the host.
    fn clear(&mut self) {
        let ends = self.left.drain(..).map(|group| spawn_blocking(move || group.finish(GRACE, false)));
        self.ends.extend(ends);
    }

    fn spawn(&mut self, id: ChildId, spec: &Spec) -> Result<u32> {
        ensure!(self.stopped.is_none(), "Boite is closing");
        let own = if spec.program.is_empty() { os::program()? } else { spec.program.clone().into() };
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
            Some(size) => os::open(command, size)?,
            None => os::spawn(command, spec.agent.as_deref().map(|whose| (&self.keeper, whose)))?,
        };
        let group = Arc::new(group);

        let (input, pending) = mpsc::unbounded_channel();
        let (interrupt, told) = watch::channel(0);
        let interrupts = screen.as_ref().and_then(|screen| screen.interrupts().ok());
        crate::task::spawn(feed(pipe, pending, told, move || {
            interrupts.as_ref().is_some_and(|interrupts| interrupts())
        }));
        let room = Arc::new(Semaphore::new(AHEAD));
        let (over, is_over) = watch::channel(false);
        let output = crate::task::spawn(hear(output, self.events.clone(), room.clone(), is_over.clone(), id));
        let failed = move |bytes, room| Event::Errors(id, bytes, room);
        let aside = Arc::new(Semaphore::new(ASIDE));
        let errors =
            errors.map(|errors| crate::task::spawn(follow(errors, self.events.clone(), aside, is_over, failed)));
        let ending = watch::Sender::new(false);
        let (events, left, told) = (self.events.clone(), (group.clone(), spec.left), ending.subscribe());
        crate::task::spawn(async move {
            let read = async {
                let _ = output.await;
                if let Some(errors) = errors {
                    let _ = errors.await;
                }
            };
            let exit = ended(exit, read, over, left, told).await;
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
                is_agent: spec.agent.is_some(),
                screen,
                since: SystemTime::now(),
                load: Load::default(),
                measured: (Instant::now(), Duration::ZERO),
                disk: Watched::default(),
                network: Watched::default(),
                input: Some(input),
                typed: spec.terminal.map(|_| Arc::new(Semaphore::new(AHEAD))),
                is_deaf: false,
                fed: 0,
                interrupt,
                ending,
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
    fn measure(&self, inside: Vec<ChildId>, traffic: bool) {
        // One that is over still says how those in it ended, until it is forgotten.
        let asked = self.children.iter().filter(|(id, child)| child.is_running() || inside.contains(id));
        let groups: Vec<_> = asked.map(|(id, child)| (*id, child.group.clone())).collect();
        let events = self.events.clone();
        spawn_blocking(move || {
            let table = Table::read();
            let all: Vec<&Group> = groups.iter().map(|(_, group)| &**group).collect();
            let mut moved = if traffic { os::traffic(&all, &table) } else { vec![] }.into_iter();
            let look = |(child, group): &(ChildId, Arc<Group>)| Seen {
                child: *child,
                usage: group.usage(&table),
                inside: if inside.contains(child) { group.inside(&table) } else { vec![] },
                moved: moved.next(),
            };
            let _ = events.blocking_send(Event::Measured(groups.iter().map(look).collect()));
        });
    }

    fn measured(&mut self, seen: Vec<Seen>) {
        let measure = |Seen { child: id, usage, inside, moved }| {
            let child = self.children.get_mut(&id)?;
            let load = child.load(usage?);
            let since = child.since.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
            let [disk, network] = moved.map(|moved| child.traffic(moved)).unwrap_or_default();
            Some(Measure { child: id, pid: child.status.pid, since, load, inside, disk, network })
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

    /// What waits for the word of an agent that has no output would wait for ever.
    fn hushed(&self, id: ChildId) {
        if let Some(child) = self.children.get(&id).filter(|child| child.is_mute()) {
            self.tell(News::Errors { child: id }, Bytes::from_static(MUTE));
            child.kill(GRACE);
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
