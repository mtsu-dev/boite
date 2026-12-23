//! The core's side of the host.
//!
//! One connection carries the orders of the core and the news of the children. A host that goes away takes its
//! children with it, and the next child to start gets another one.

use crate::{
    frame::{self, Bounds, ChildId, Exit, Measure, News, Order, Size, Spec, Status, VERSION},
    os,
};
use anyhow::{Context, Error, Result, anyhow, bail};
use bytes::Bytes;
use std::{
    collections::{HashMap, VecDeque},
    future::pending,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};
use tokio::{
    io::AsyncRead,
    sync::{
        Notify,
        mpsc::{self, error::TryRecvError},
        oneshot,
    },
    task::spawn_blocking,
    time::{sleep, timeout},
};

/// How long a host has to greet, and one that is not of this version to leave.
const PATIENCE: Duration = Duration::from_secs(10);

/// An order, with its body.
type Said = (Order, Bytes);

/// The host of one data folder. Cloning it is free.
#[derive(Clone)]
pub struct Host {
    orders: mpsc::UnboundedSender<Said>,
    children: Children,
    begin: Arc<Notify>,
}

/// Who waits for the news of the host.
#[derive(Clone, Default)]
struct Children(Arc<Mutex<Hearers>>);

#[derive(Default)]
struct Hearers {
    /// The children the core follows, each with who hears it.
    children: HashMap<ChildId, mpsc::UnboundedSender<Output>>,
    /// Who asked for a measure, in the order they did.
    measures: VecDeque<oneshot::Sender<Vec<Measure>>>,
    /// Who hears what is about no child in particular.
    notes: Option<mpsc::UnboundedSender<News>>,
    /// What every host is told first.
    bounds: Bounds,
}

/// What a child says. The last thing is always how it ended.
#[derive(Debug)]
pub enum Output {
    Started {
        pid: u32,
    },
    /// `at` is how much it had written before, `received` how much of its input the host has.
    Wrote {
        at: u64,
        bytes: Bytes,
        received: u64,
    },
    Errors(Bytes),
    Exited(Exit),
    /// It could not be started, or the host itself is gone.
    Lost(String),
}

impl Host {
    /// Finds the host of the data folder `dir`, or starts it with `program host`. Also gives the children that
    /// outlived the previous core.
    pub async fn connect(dir: &Path, program: &Path) -> Result<(Self, Vec<Status>)> {
        let held = Self::hold(dir, program).await?;
        held.0.begin();
        Ok(held)
    }

    /// The same for a core that may not stay. The host hears none of its orders until they [begin](Self::begin).
    pub async fn hold(dir: &Path, program: &Path) -> Result<(Self, Vec<Status>)> {
        let (stream, survivors) = greet(dir, program).await?;
        let (orders, outbox) = mpsc::unbounded_channel();
        let children = Children::default();
        let link =
            Link { dir: dir.into(), program: program.into(), outbox, children: children.clone(), stopped: false };
        let begin = Arc::new(Notify::new());
        let begun = begin.clone();
        tokio::spawn(async move {
            begun.notified().await;
            link.keep(stream).await;
        });
        Ok((Self { orders, children, begin }, survivors))
    }

    pub fn begin(&self) {
        self.begin.notify_one();
    }

    /// Starts a process. Whether it could be started is the first thing the child says.
    pub fn spawn(&self, id: ChildId, spec: Spec) -> Child {
        self.follow(id, 0, Order::Spawn { child: id, spec })
    }

    /// Takes back a child that outlived the previous core, from the first byte that one had not saved.
    /// `sent` is what its input had received.
    pub fn adopt(&self, id: ChildId, from: u64, sent: u64) -> Child {
        self.follow(id, sent, Order::Read { child: id, from })
    }

    pub fn new_child() -> Result<ChildId> {
        getrandom::u64().map_err(|error| anyhow!("no randomness: {error}"))
    }

    /// What each child that runs uses, with everything it started, and the processes of those `inside`. Empty when the
    /// host is away.
    pub async fn measure(&self, inside: Vec<ChildId>) -> Vec<Measure> {
        self.look(inside, false).await
    }

    /// The same with what they move on the disks and over the network, of which only what passes between two of these
    /// is known. It costs more than the rest together.
    pub async fn watch(&self) -> Vec<Measure> {
        self.look(vec![], true).await
    }

    async fn look(&self, inside: Vec<ChildId>, traffic: bool) -> Vec<Measure> {
        let (asks, measured) = oneshot::channel();
        {
            // Held while the order leaves, for the answers come in the order of the questions.
            let mut hearers = self.children.lock();
            if self.orders.send((Order::Measure { inside, traffic }, Bytes::new())).is_ok() {
                hearers.measures.push_back(asks);
            }
        }
        measured.await.unwrap_or_default()
    }

    /// Holds the children that are agents to this, those of a later host too.
    pub fn bound(&self, bounds: Bounds) {
        self.children.lock().bounds = bounds;
        let _ = self.orders.send((Order::Bound(bounds), Bytes::new()));
    }

    /// Ends what an agent left running with nobody above it, where the system tells.
    pub fn tidy(&self, child: ChildId) {
        let _ = self.orders.send((Order::Tidy { child }, Bytes::new()));
    }

    /// What came of those bounds, from now on.
    pub fn notes(&self) -> mpsc::UnboundedReceiver<News> {
        let (tell, notes) = mpsc::unbounded_channel();
        self.children.lock().notes = Some(tell);
        notes
    }

    /// Ends a child and everything it started: politely, then by force after `grace`.
    pub fn kill(&self, child: ChildId, grace: Duration) {
        let _ = self.orders.send((Order::Kill { child, grace: grace.as_millis() as u64 }, Bytes::new()));
    }

    /// Ends one process of a child and what that one started, unless it is gone.
    pub fn end(&self, child: ChildId, pid: u32, since: u64) {
        let _ = self.orders.send((Order::End { child, pid, since }, Bytes::new()));
    }

    /// Ends a child nobody follows any more.
    pub fn discard(&self, id: ChildId) {
        for said in discard(id) {
            let _ = self.orders.send(said);
        }
    }

    /// Ends every child, then the host itself, and waits until it is done.
    pub async fn stop(&self) {
        let _ = self.orders.send((Order::Stop, Bytes::new()));
        self.orders.closed().await;
    }

    /// Follows a child from `order` on. Both happen under one lock: a link that ends knows of the two or of none.
    fn follow(&self, id: ChildId, sent: u64, order: Order) -> Child {
        let (news, output) = mpsc::unbounded_channel();
        let mut hearers = self.children.lock();
        if self.orders.send((order, Bytes::new())).is_ok() {
            hearers.children.insert(id, news);
        }
        drop(hearers);
        Child { id, sent, host: self.clone(), output }
    }
}

fn discard(child: ChildId) -> [Said; 2] {
    [(Order::Kill { child, grace: 0 }, Bytes::new()), (Order::Forget { child }, Bytes::new())]
}

impl Children {
    fn lock(&self) -> MutexGuard<'_, Hearers> {
        self.0.lock().expect("no panic while held")
    }

    /// Hands each child its news. Gives why that ended.
    async fn listen(&self, from: &mut (impl AsyncRead + Unpin)) -> Error {
        loop {
            let (child, output) = match frame::read(from).await {
                Ok(Some((News::Started { child, pid }, _))) => (child, Output::Started { pid }),
                Ok(Some((News::Failed { child, error }, _))) => (child, Output::Lost(error)),
                Ok(Some((News::Output { child, at, received }, bytes))) => {
                    (child, Output::Wrote { at, bytes, received })
                }
                Ok(Some((News::Errors { child }, bytes))) => (child, Output::Errors(bytes)),
                Ok(Some((News::Exited { child, exit }, _))) => (child, Output::Exited(exit)),
                Ok(Some((News::Measured { children }, _))) => {
                    if let Some(asked) = self.lock().measures.pop_front() {
                        let _ = asked.send(children);
                    }
                    continue;
                }
                Ok(Some((News::Hello { .. }, _))) => continue,
                Ok(None) => return anyhow!("the host ended"),
                Err(error) => return error.context("the host cannot be understood"),
                // What is about no child in particular.
                Ok(Some((news, _))) => {
                    let _ = self.lock().notes.as_ref().map(|notes| notes.send(news));
                    continue;
                }
            };
            if let Some(to) = self.lock().children.get(&child) {
                let _ = to.send(output);
            }
        }
    }
}

/// The connection to the host, and what it takes to make another.
struct Link {
    dir: PathBuf,
    program: PathBuf,
    outbox: mpsc::UnboundedReceiver<Said>,
    children: Children,
    /// No other host will follow this one.
    stopped: bool,
}

impl Link {
    async fn keep(mut self, stream: os::Stream) {
        let mut link = Ok((stream, vec![]));
        loop {
            let end = match link {
                Ok((stream, first)) => self.talk(stream, first).await,
                Err(error) => error,
            };
            if self.lose(&format!("{end:#}")) {
                return;
            }
            link = self.again().await;
        }
    }

    /// Carries orders and news, `first` before the others. Gives why that ended.
    async fn talk(&mut self, stream: os::Stream, first: Vec<Said>) -> Error {
        let (mut from, mut to) = tokio::io::split(stream);
        let Self { outbox, children, stopped, .. } = self;
        let mut first = first.into_iter();
        let tell = async {
            loop {
                let next = match first.next() {
                    Some(said) => Some(said),
                    None => outbox.recv().await,
                };
                let Some((order, body)) = next else { return };
                *stopped |= matches!(order, Order::Stop);
                if frame::write(&mut to, &order, &body).await.is_err() {
                    // The news ends as well, and says why.
                    pending::<()>().await;
                }
            }
        };
        tokio::select! {
            end = children.listen(&mut from) => end,
            () = tell => anyhow!("nobody follows the host any more"),
        }
    }

    /// The host is gone, its children with it, and whatever they had yet to be told. Says whether that is for good.
    fn lose(&mut self, why: &str) -> bool {
        // Under this lock no child starts in between.
        let mut hearers = self.children.lock();
        loop {
            match self.outbox.try_recv() {
                Ok((Order::Stop, _)) | Err(TryRecvError::Disconnected) => {
                    self.stopped = true;
                    break;
                }
                Ok(_) => {}
                Err(TryRecvError::Empty) => break,
            }
        }
        if self.stopped {
            self.outbox.close();
        }
        hearers.measures.clear();
        for (_, child) in hearers.children.drain() {
            let _ = child.send(Output::Lost(why.into()));
        }
        self.stopped
    }

    /// Waits for a child to start, and finds it another host.
    async fn again(&mut self) -> Result<(os::Stream, Vec<Said>)> {
        let order = loop {
            match self.outbox.recv().await {
                Some(said @ (Order::Spawn { .. } | Order::Read { .. }, _)) => break said,
                Some((Order::Stop, _)) | None => {
                    self.stopped = true;
                    bail!("the host has ended");
                }
                Some((Order::Measure { .. }, _)) => self.children.lock().measures.clear(),
                // For a child that went with its host.
                Some(_) => {}
            }
        };
        let (stream, left) = greet(&self.dir, &self.program).await?;
        // The same host on another connection may still have children nobody follows any more.
        let left = left.into_iter().flat_map(|status| discard(status.child));
        let bounds = Order::Bound(self.children.lock().bounds);
        Ok((stream, left.chain([(bounds, Bytes::new()), order]).collect()))
    }
}

/// Finds the host of the data folder `dir`, or starts it. Also gives the children it has.
async fn greet(dir: &Path, program: &Path) -> Result<(os::Stream, Vec<Status>)> {
    let mut found = os::connect(dir).await.ok();
    for _ in 0..3 {
        let mut stream = match found.take() {
            Some(stream) => stream,
            None => start(dir, program).await?,
        };
        if let Ok(Ok((VERSION, children))) = timeout(PATIENCE, hello(&mut stream)).await {
            return Ok((stream, children));
        }
        // It was ending, or another version of Boite left it. It closes the connection as it goes.
        let leaves = async {
            let _ = frame::write(&mut stream, &Order::Stop, &[]).await;
            while frame::read::<News>(&mut stream).await.is_ok_and(|frame| frame.is_some()) {}
        };
        let _ = timeout(PATIENCE, leaves).await;
    }
    bail!("the host does not greet back, see {}", dir.join("host.log").display())
}

async fn hello(stream: &mut os::Stream) -> Result<(u32, Vec<Status>)> {
    frame::write(stream, &Order::Hello { version: VERSION }, &[]).await?;
    match frame::read(stream).await? {
        Some((News::Hello { version, children }, _)) => Ok((version, children)),
        _ => bail!("the host did not greet back"),
    }
}

/// Starts a host, and waits until it answers.
async fn start(dir: &Path, program: &Path) -> Result<os::Stream> {
    let (own, folder) = (program.to_path_buf(), dir.to_path_buf());
    let started = spawn_blocking(move || os::detached(&own, &folder)).await?;
    started.with_context(|| format!("could not start {}", program.display()))?;
    for _ in 0..600 {
        sleep(Duration::from_millis(5)).await;
        if let Ok(stream) = os::connect(dir).await {
            return Ok(stream);
        }
    }
    bail!("the host did not answer within 3 s, see {}", dir.join("host.log").display())
}

/// A process the host runs. Dropping it leaves the process running, for the next core to adopt.
pub struct Child {
    pub id: ChildId,
    /// How many bytes its input received.
    pub sent: u64,
    host: Host,
    output: mpsc::UnboundedReceiver<Output>,
}

impl Child {
    /// The next thing it says. Nothing follows [`Output::Exited`] or [`Output::Lost`].
    pub async fn next(&mut self) -> Output {
        self.output.recv().await.unwrap_or_else(|| Output::Lost("the host has ended".into()))
    }

    /// What it has already said and nobody has heard yet, if anything.
    pub fn try_next(&mut self) -> Option<Output> {
        self.output.try_recv().ok()
    }

    pub fn write(&mut self, bytes: impl Into<Bytes>) {
        let bytes = bytes.into();
        let at = self.sent;
        self.sent += bytes.len() as u64;
        self.order(Order::Write { child: self.id, at }, bytes);
    }

    pub fn close_input(&self) {
        self.order(Order::CloseInput { child: self.id }, Bytes::new());
    }

    /// Everything it wrote before `upto` is saved: the host may forget it.
    pub fn ack(&self, upto: u64) {
        self.order(Order::Ack { child: self.id, upto }, Bytes::new());
    }

    pub fn kill(&self, grace: Duration) {
        self.host.kill(self.id, grace);
    }

    pub fn resize(&self, size: Size) {
        self.order(Order::Resize { child: self.id, size }, Bytes::new());
    }

    /// Its end is known and saved.
    pub fn forget(self) {
        self.host.children.lock().children.remove(&self.id);
        self.order(Order::Forget { child: self.id }, Bytes::new());
    }

    fn order(&self, order: Order, body: Bytes) {
        // A host that is gone says so through `next`.
        let _ = self.host.orders.send((order, body));
    }
}
