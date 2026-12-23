//! What the core and the host say to each other: a line of JSON for the meaning, then raw bytes for the output.

use anyhow::{Context, Result, ensure};
use bytes::Bytes;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Changes when an older host could not follow. The core then ends that host, its children with it, and starts its own.
pub const VERSION: u32 = 4;

/// The core names each child itself, so that it can write the name down before the child exists.
pub type ChildId = u64;

/// Core to host.
#[derive(Debug, Serialize, Deserialize)]
pub enum Order {
    Hello {
        version: u32,
    },
    Spawn {
        child: ChildId,
        spec: Spec,
    },
    /// The body goes to the child's input, `at` bytes from its start. Bytes it already has are skipped, so the
    /// core may repeat what it is not sure it sent.
    Write {
        child: ChildId,
        at: u64,
    },
    CloseInput {
        child: ChildId,
    },
    /// Send what the child wrote, starting `from` bytes in.
    Read {
        child: ChildId,
        from: u64,
    },
    /// Everything before `upto` is safe with the core. The host may forget it.
    Ack {
        child: ChildId,
        upto: u64,
    },
    /// The terminal of the child has another size.
    Resize {
        child: ChildId,
        size: Size,
    },
    /// Say what every child that runs uses, and which processes those `inside` are.
    Measure {
        inside: Vec<ChildId>,
    },
    /// End one process of a child, and what that one started.
    End {
        child: ChildId,
        pid: u32,
        since: u64,
    },
    /// End the child and everything it started: politely, then by force once `grace` milliseconds have passed.
    Kill {
        child: ChildId,
        grace: u64,
    },
    /// The core knows the child ended and will not ask about it again.
    Forget {
        child: ChildId,
    },
    /// End every child, then the host.
    Stop,
}

/// Host to core.
#[derive(Debug, Serialize, Deserialize)]
pub enum News {
    Hello {
        version: u32,
        children: Vec<Status>,
    },
    Started {
        child: ChildId,
        pid: u32,
    },
    Failed {
        child: ChildId,
        error: String,
    },
    /// The body is what the child wrote, `at` bytes from the start of its output. `received` is how much of its input
    /// is safe with the host by now.
    Output {
        child: ChildId,
        at: u64,
        received: u64,
    },
    /// The body is what it wrote to its error stream.
    Errors {
        child: ChildId,
    },
    /// Sent after the last of its output.
    Exited {
        child: ChildId,
        exit: Exit,
    },
    /// Children of a system that does not say are left out.
    Measured {
        children: Vec<Measure>,
    },
}

/// A process to start.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Spec {
    /// Without a name, the one that the host itself runs, which no installer has to replace.
    pub program: String,
    pub args: Vec<String>,
    /// Variables to set, or to remove with `None`, on top of the host's own.
    pub env: Vec<(String, Option<String>)>,
    /// It has none but those: what the host itself was started with can hold a key.
    pub alone: bool,
    pub cwd: String,
    /// A folder of its own for what it unpacks, with what says so in its variables. It goes with the process.
    #[serde(default)]
    pub scratch: Option<String>,
    /// It has a terminal of this size rather than pipes. What it shows is its output, errors included.
    pub terminal: Option<Size>,
    /// The most memory it may use, with all it starts. Windows holds it to that: an allocation beyond it fails. No
    /// other system does so for whoever is not its administrator.
    pub memory: Option<u64>,
}

/// Of a terminal, in characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exit {
    pub code: Option<i32>,
    pub signal: Option<i32>,
}

/// A child the host had when the core connected.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Status {
    pub child: ChildId,
    pub pid: u32,
    /// How many bytes its input received, and how many it wrote.
    pub received: u64,
    pub wrote: u64,
    /// Whether its input is closed.
    pub closed: bool,
    pub exit: Option<Exit>,
}

/// A child that runs, and what it uses.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Measure {
    pub child: ChildId,
    pub pid: u32,
    /// When it started, in milliseconds since 1970.
    pub since: u64,
    pub load: Load,
    /// Its processes, itself included, where somebody asked and the system says.
    pub inside: Vec<Process>,
}

/// One process of a child.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Process {
    pub pid: u32,
    pub parent: Option<u32>,
    /// The program it runs, and all it was started with.
    pub program: String,
    pub line: Option<String>,
    /// When it started, in milliseconds since 1970.
    pub since: u64,
    /// For how many milliseconds it had a processor.
    pub busy: u64,
    pub memory: u64,
    /// The most memory it had.
    pub peak: Option<u64>,
    /// How many bytes it read and wrote.
    pub moved: Option<u64>,
    pub ended: Option<Ended>,
}

/// When a process ended, in milliseconds since 1970, and with what code. Only Windows tells: elsewhere one that ended
/// is not there any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ended {
    pub at: u64,
    pub code: i32,
}

/// What a child and everything it started use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Load {
    pub processes: u32,
    /// Of all the processors together, since the reading before.
    pub cpu_percent: f32,
    pub memory: u64,
}

/// Larger than any body either side makes: a length beyond it is noise, not a frame.
const MAX: u32 = 64 << 20;

pub async fn write(to: &mut (impl AsyncWrite + Unpin), head: &impl Serialize, body: &[u8]) -> Result<()> {
    let head = serde_json::to_vec(head)?;
    let mut start = Vec::with_capacity(8 + head.len());
    start.extend_from_slice(&u32::try_from(head.len())?.to_le_bytes());
    start.extend_from_slice(&u32::try_from(body.len())?.to_le_bytes());
    start.extend_from_slice(&head);
    to.write_all(&start).await?;
    to.write_all(body).await?;
    Ok(to.flush().await?)
}

/// The next frame, or `None` once the other side has gone.
pub async fn read<H: DeserializeOwned>(from: &mut (impl AsyncRead + Unpin)) -> Result<Option<(H, Bytes)>> {
    let Ok(head) = from.read_u32_le().await else { return Ok(None) };
    let body = from.read_u32_le().await?;
    ensure!(head <= MAX && body <= MAX, "a frame of {head} + {body} bytes: this is not a Boite host");
    let mut frame = vec![0; (head + body) as usize];
    from.read_exact(&mut frame).await?;
    let mut frame = Bytes::from(frame);
    let body = frame.split_off(head as usize);
    Ok(Some((serde_json::from_slice(&frame).context("a frame the other side should not have sent")?, body)))
}
