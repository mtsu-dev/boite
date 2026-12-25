//! The connection to the host: how one is found or started, and what becomes of the children of one that is gone.

use super::{Children, Output, Said, discard};
use crate::{
    frame::{self, News, Order, Status, VERSION},
    os,
    task::spawn_blocking,
};
use anyhow::{Context, Error, Result, anyhow, bail};
use bytes::Bytes;
use std::{
    future::pending,
    path::{Path, PathBuf},
    process::Child,
    time::{Duration, Instant},
};
use tokio::{
    sync::mpsc::{self, error::TryRecvError},
    time::{sleep, timeout},
};

/// How long a host has to start, and to greet. A machine can be too busy to run it for a while, and one that is given up
/// takes every agent with it.
const PATIENCE: Duration = Duration::from_secs(60);
/// How long one that is not of this version has to leave.
const LEAVES: Duration = Duration::from_secs(10);

/// The connection to the host, and what it takes to make another.
pub struct Link {
    pub dir: PathBuf,
    pub program: PathBuf,
    pub outbox: mpsc::UnboundedReceiver<Said>,
    pub children: Children,
    /// No other host will follow this one.
    pub stopped: bool,
}

impl Link {
    pub async fn keep(mut self, stream: os::Stream) {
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
pub async fn greet(dir: &Path, program: &Path) -> Result<(os::Stream, Vec<Status>)> {
    let mut found = os::connect(dir).await.ok();
    for _ in 0..3 {
        let mut stream = match found.take() {
            Some(stream) => stream,
            None => start(dir, program).await?,
        };
        match timeout(PATIENCE, hello(&mut stream)).await {
            Ok(Ok((VERSION, children))) => return Ok((stream, children)),
            Ok(_) => {}
            Err(_) => break,
        }
        // It was ending, or another version of Boite left it. It closes the connection as it goes.
        let leaves = async {
            let _ = frame::write(&mut stream, &Order::Stop, &[]).await;
            while frame::read::<News>(&mut stream).await.is_ok_and(|frame| frame.is_some()) {}
        };
        let _ = timeout(LEAVES, leaves).await;
    }
    bail!("the host does not greet back, see {}", dir.join("host.log").display())
}

async fn hello(stream: &mut os::Stream) -> Result<(u32, Vec<Status>)> {
    frame::write(stream, &Order::Hello { version: VERSION }, &[]).await?;
    loop {
        match frame::read(stream).await? {
            Some((News::Hello { version, children }, _)) => return Ok((version, children)),
            // Its agents are at work, and it tells whoever is there what they say on their error stream.
            Some(_) => {}
            None => bail!("the host did not greet back"),
        }
    }
}

/// Starts a host, and waits until it answers.
async fn start(dir: &Path, program: &Path) -> Result<os::Stream> {
    let (own, folder) = (program.to_path_buf(), dir.to_path_buf());
    let started = spawn_blocking(move || os::detached(&own, &folder)).await?;
    let mut process = started.with_context(|| format!("could not start {}", program.display()))?;
    let (log, until) = (dir.join("host.log"), Instant::now() + PATIENCE);
    while Instant::now() < until {
        sleep(Duration::from_millis(5)).await;
        if let Ok(stream) = os::connect(dir).await {
            return Ok(stream);
        }
        if let Some(Ok(Some(status))) = process.as_mut().map(Child::try_wait) {
            bail!("the host ended before it answered ({status}), see {}", log.display());
        }
    }
    bail!("the host did not answer within {} s, see {}", PATIENCE.as_secs(), log.display())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// The machine is too busy to run it, and its agents are at work.
    #[tokio::test(start_paused = true)]
    async fn a_host_that_greets_late_is_not_told_to_stop() {
        let folder = std::env::temp_dir().join(format!("boite-late-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut listener = os::Listener::bind(&folder).unwrap();
        let late = async {
            let mut stream = listener.accept().await.unwrap();
            let first = frame::read::<Order>(&mut stream).await.unwrap();
            assert!(matches!(first, Some((Order::Hello { version: VERSION }, _))), "{first:?}");
            sleep(Duration::from_secs(45)).await;
            let news = News::Hello { version: VERSION, children: vec![] };
            frame::write(&mut stream, &news, &[]).await.unwrap();
            frame::read::<Order>(&mut stream).await.unwrap()
        };
        let core = async {
            let (_, children) = greet(&folder, Path::new("nothing starts another")).await.unwrap();
            assert!(children.is_empty());
        };
        let (next, ()) = tokio::join!(late, core);
        assert!(next.is_none(), "{next:?}");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
