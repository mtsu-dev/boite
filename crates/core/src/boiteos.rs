//! The socket where BoiteOS says what concerns this core: the [commands](crate::root) that an agent wants run as root,
//! and the [screens](crate::screens) that their programs have. A line is one JSON object.

use crate::error::log;
use anyhow::ensure;
use serde_json::{Value, json};
use std::{
    env, io,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, split},
    sync::mpsc::{UnboundedSender, unbounded_channel},
    time::sleep,
};

/// What a person reads while it is away.
pub const SILENT: &str = "BoiteOS does not answer";
const SOCKET: &str = "/run/boiteos/agents.sock";
/// It comes with BoiteOS, whose socket is away for a moment when the system starts again.
const SHIM: &str = "/usr/lib/boiteos/agents/shim";
/// The longest line the system says.
const LONGEST: u64 = 64 << 10;
/// How long to wait after a lost connection, twice as long each time until `RARELY`.
const SOON: Duration = Duration::from_secs(1);
const RARELY: Duration = Duration::from_secs(30);
/// The same for a system from before what is asked, which an update may change.
const LATER: Duration = Duration::from_secs(10 * 60);

pub enum News {
    /// The system listens to what is sent there, and says again all that there is.
    Open(UnboundedSender<String>),
    Said(Value),
    /// Nothing is known any more until it opens again.
    Lost,
}

/// Where it is, on a machine that runs BoiteOS.
pub fn socket() -> Option<PathBuf> {
    let socket = env::var_os("BOITEOS_AGENTS_SOCKET").filter(|path| !path.is_empty());
    let socket = socket.map_or_else(|| SOCKET.into(), PathBuf::from);
    let is_off = env::var_os("BOITE_ROOT_REQUESTS").is_some_and(|told| told == "0");
    let is_there = || socket.exists() || Path::new(SHIM).exists();
    (cfg!(target_os = "linux") && !is_off && is_there()).then_some(socket)
}

/// Watches one thing there for as long as the core runs.
pub fn watch(socket: PathBuf, what: &'static str, hear: impl Fn(News) + Send + Sync + 'static) {
    host::task::spawn(async move {
        let mut wait = SOON;
        loop {
            // It is away while the system starts again.
            follow(&socket, what, &hear, &mut wait).await.ok();
            hear(News::Lost);
            sleep(wait).await;
            wait = (wait * 2).min(wait.max(RARELY));
        }
    });
}

async fn follow(socket: &Path, what: &str, hear: &impl Fn(News), wait: &mut Duration) -> anyhow::Result<()> {
    let (reads, mut writes) = split(host::dial(socket).await?);
    let (sends, mut waiting) = unbounded_channel::<String>();
    sends.send(json!({ "op": what, what: { "do": "watch" } }).to_string()).ok();
    host::task::spawn(async move {
        while let Some(line) = waiting.recv().await {
            if writes.write_all(format!("{line}\n").as_bytes()).await.is_err() {
                break;
            }
        }
    });
    let mut reads = BufReader::new(reads);
    let first = line(&mut reads).await?;
    if first.get("watching").is_none() {
        log!("this BoiteOS has no {what} to watch: {first}");
        *wait = LATER;
        return Ok(());
    }
    *wait = SOON;
    hear(News::Open(sends));
    loop {
        hear(News::Said(line(&mut reads).await?));
    }
}

pub async fn line(reads: &mut (impl AsyncBufRead + Unpin)) -> anyhow::Result<Value> {
    let mut line = vec![];
    reads.take(LONGEST).read_until(b'\n', &mut line).await?;
    ensure!(line.ends_with(b"\n"), io::Error::from(io::ErrorKind::UnexpectedEof));
    Ok(serde_json::from_slice(&line)?)
}
