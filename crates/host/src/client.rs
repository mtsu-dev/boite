//! The core's side of the host.

use crate::{
    frame::{self, ChildId, Exit, News, Order, Spec, Status, VERSION},
    os,
};
use anyhow::{Context, Result, anyhow, bail};
use bytes::Bytes;
use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{io::AsyncRead, sync::mpsc};

/// The host of one data folder. Cloning it is free.
#[derive(Clone)]
pub struct Host {
    orders: mpsc::UnboundedSender<(Order, Bytes)>,
    children: Arc<Mutex<HashMap<ChildId, mpsc::UnboundedSender<Output>>>>,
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
        let mut stream = match os::connect(dir).await {
            Ok(stream) => stream,
            Err(_) => start(dir, program).await?,
        };
        let children = loop {
            frame::write(&mut stream, &Order::Hello { version: VERSION }, &[]).await?;
            match frame::read(&mut stream).await? {
                Some((News::Hello { version: VERSION, children }, _)) => break children,
                Some((News::Hello { .. }, _)) => {
                    frame::write(&mut stream, &Order::Stop, &[]).await?;
                    // It closes the connection as it ends.
                    while frame::read::<News>(&mut stream).await.is_ok_and(|frame| frame.is_some()) {}
                    stream = start(dir, program).await?;
                }
                _ => bail!("the host did not greet back"),
            }
        };

        let (from, mut to) = tokio::io::split(stream);
        let (orders, mut outbox) = mpsc::unbounded_channel::<(Order, Bytes)>();
        let writer = tokio::spawn(async move {
            while let Some((order, body)) = outbox.recv().await {
                if frame::write(&mut to, &order, &body).await.is_err() {
                    return;
                }
            }
        });
        let host = Self { orders, children: Arc::default() };
        let listener = host.clone();
        tokio::spawn(async move {
            listener.listen(from).await;
            writer.abort();
        });
        Ok((host, children))
    }

    /// Hands each child its news, until the host goes away.
    async fn listen(self, mut from: impl AsyncRead + Unpin) {
        let reason = loop {
            let (child, output) = match frame::read(&mut from).await {
                Ok(Some((News::Started { child, pid }, _))) => (child, Output::Started { pid }),
                Ok(Some((News::Failed { child, error }, _))) => (child, Output::Lost(error)),
                Ok(Some((News::Output { child, at, received }, bytes))) => {
                    (child, Output::Wrote { at, bytes, received })
                }
                Ok(Some((News::Errors { child }, bytes))) => (child, Output::Errors(bytes)),
                Ok(Some((News::Exited { child, exit }, _))) => (child, Output::Exited(exit)),
                Ok(Some((News::Hello { .. }, _))) => continue,
                Ok(None) => break "the host ended".to_string(),
                Err(error) => break format!("the host cannot be understood: {error:#}"),
            };
            let children = self.children.lock().expect("no panic while held");
            if let Some(to) = children.get(&child) {
                let _ = to.send(output);
            }
        };
        for (_, child) in self.children.lock().expect("no panic while held").drain() {
            let _ = child.send(Output::Lost(reason.clone()));
        }
    }

    /// Starts a process. Whether it could be started is the first thing the child says.
    pub fn spawn(&self, id: ChildId, spec: Spec) -> Child {
        let child = self.follow(id, 0);
        child.order(Order::Spawn { child: id, spec }, Bytes::new());
        child
    }

    /// Takes back a child that outlived the previous core, from the first byte that one had not saved.
    /// `sent` is what its input had received.
    pub fn adopt(&self, id: ChildId, from: u64, sent: u64) -> Child {
        let child = self.follow(id, sent);
        child.order(Order::Read { child: id, from }, Bytes::new());
        child
    }

    pub fn new_child() -> Result<ChildId> {
        getrandom::u64().map_err(|error| anyhow!("no randomness: {error}"))
    }

    /// Ends a child nobody follows any more.
    pub fn discard(&self, id: ChildId) {
        let _ = self.orders.send((Order::Kill { child: id, grace: 0 }, Bytes::new()));
        let _ = self.orders.send((Order::Forget { child: id }, Bytes::new()));
    }

    /// Ends every child, then the host itself, and waits until it is done.
    pub async fn stop(&self) {
        let _ = self.orders.send((Order::Stop, Bytes::new()));
        self.orders.closed().await;
    }

    fn follow(&self, id: ChildId, sent: u64) -> Child {
        let (news, output) = mpsc::unbounded_channel();
        self.children.lock().expect("no panic while held").insert(id, news);
        Child { id, sent, host: self.clone(), output }
    }
}

/// Starts a host, and waits until it answers.
async fn start(dir: &Path, program: &Path) -> Result<os::Stream> {
    os::detached(program, dir).with_context(|| format!("could not start {}", program.display()))?;
    for _ in 0..600 {
        tokio::time::sleep(Duration::from_millis(5)).await;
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
        self.output.recv().await.unwrap_or_else(|| Output::Lost("it is no longer followed".into()))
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
        self.order(Order::Kill { child: self.id, grace: grace.as_millis() as u64 }, Bytes::new());
    }

    /// Its end is known and saved.
    pub fn forget(self) {
        self.host.children.lock().expect("no panic while held").remove(&self.id);
        self.order(Order::Forget { child: self.id }, Bytes::new());
    }

    fn order(&self, order: Order, body: Bytes) {
        // A host that is gone says so through `next`.
        let _ = self.host.orders.send((order, body));
    }
}
