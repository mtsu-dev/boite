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
    /// Say what every child that runs uses, and which processes those `inside` are. With `traffic`, what they move too.
    Measure {
        inside: Vec<ChildId>,
        traffic: bool,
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
    /// What children that are agents are held to, from now on.
    Bound(Bounds),
    /// Ends what an agent left running with nobody above it.
    Tidy {
        child: ChildId,
    },
    /// The core knows the child ended and will not ask about it again.
    Forget {
        child: ChildId,
    },
    /// End every child, then the host.
    Stop,
}

/// What agents may not do to a machine that somebody else works on. A system that cannot see to one of these ignores it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bounds {
    /// Their windows stay behind the one a person works in.
    pub behind: bool,
    /// They play nothing.
    pub silent: bool,
    /// How much of all the processors they may have together, in percent.
    pub busy: Option<u8>,
    /// The most memory of one of them with all it started, and of all of them. What asks for more is refused it.
    pub each: Option<u64>,
    pub all: Option<u64>,
}

/// Host to core.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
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
    /// A window of an agent came to the front, and went behind the others. `restored`: the one before it is in front
    /// again.
    Pushed {
        whose: String,
        pid: u32,
        title: String,
        restored: bool,
    },
    /// A process of an agent had a sound, and has none for as long as it runs.
    Muted {
        whose: String,
        pid: u32,
    },
    /// An agent was refused memory. `all`: they have as much together as they may.
    Refused {
        whose: String,
        all: bool,
    },
    /// A process that an agent left running was ended.
    Tidied {
        whose: String,
        pid: u32,
        program: String,
    },
    /// Why something does not work on this machine, once.
    Note {
        text: String,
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
    /// Whose agent this is or works for, which is then held to the [`Bounds`]. Any other child is one that a person
    /// started to see.
    pub agent: Option<String>,
    /// What becomes of what it left running.
    #[serde(default)]
    pub left: Left,
}

/// What becomes of what a child left running, once it ended by itself. All of it ends with one that is told to end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Left {
    /// It ends too, as far as it stayed in the group of the child.
    #[default]
    Ends,
    /// It goes on, as what a person started in a terminal does.
    GoesOn,
    /// It goes on, and the child is over only once all of it let go of its output.
    IsWaitedFor,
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
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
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
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Measure {
    pub child: ChildId,
    pub pid: u32,
    /// When it started, in milliseconds since 1970.
    pub since: u64,
    pub load: Load,
    /// Its processes, itself included, where somebody asked and the system says.
    pub inside: Vec<Process>,
    /// What it moves on the disks and over the network, where somebody asked and the system says.
    pub disk: Option<Traffic>,
    pub network: Option<Traffic>,
}

/// What a child was seen to read and to write.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Traffic {
    /// When somebody began to look, in milliseconds since 1970.
    pub since: u64,
    pub read: u64,
    pub wrote: u64,
    /// The bytes of a second, both ways, once two looks are far enough apart.
    pub pace: Option<[f64; 2]>,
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
    /// What they asked the system for, which is what their limits count.
    pub memory: u64,
    /// What of it is in the memory of the machine, where that is another number.
    #[serde(default)]
    pub resident: Option<u64>,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_length_nobody_writes_is_refused_before_it_is_read() {
        let mut said = vec![];
        write(&mut said, &"head", b"body").await.unwrap();
        let mut from = &said[..];
        assert_eq!(read(&mut from).await.unwrap(), Some(("head".to_owned(), Bytes::from_static(b"body"))));
        assert!(read::<String>(&mut from).await.unwrap().is_none());
        said[7] = 0xff;
        let error = read::<String>(&mut &said[..]).await.unwrap_err();
        assert!(error.to_string().ends_with("this is not a Boite host"), "{error}");
    }
}
