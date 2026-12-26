//! What goes over a stream: frames, each with its length before it. Between two machines they are sealed, with a key for
//! each direction and a counter as the nonce, so one that is cut, sent again or out of its turn cannot be read, and the
//! stream ends there. A direction ends with a frame that says so. One that just stops is broken.

use crate::group::seal;
use anyhow::anyhow;
use bytes::Bytes;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use std::{fmt, io, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    time::{sleep, timeout},
};

const LABEL: &str = "boite-builds-v1";
/// How much of the stream one frame has at most.
pub const LARGEST: usize = 64 << 10;
/// How long nothing is said before a frame says just that.
const QUIET: Duration = Duration::from_secs(20);
/// How long nothing comes before the other side is taken for lost.
const LOST: Duration = Duration::from_secs(70);
/// How long the last words may take.
const FAREWELL: Duration = Duration::from_secs(2);
const TAG: usize = 16;

/// What `boite builds link` ends with when the machine cannot be reached now, and when it has no fleet.
pub const AWAY: u8 = 255;
pub const NO_FLEET: u8 = 127;

const DATA: u8 = 0;
const END: u8 = 1;
const PING: u8 = 2;
const FAULT: u8 = 3;

/// Why a stream is over before both sides said that they are done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub code: u8,
    pub why: String,
}

impl Fault {
    pub fn new(code: u8, why: impl Into<String>) -> Self {
        Self { code, why: why.into() }
    }

    pub fn away(why: impl Into<String>) -> Self {
        Self::new(AWAY, why)
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        to.write_str(&self.why)
    }
}

pub enum Frame {
    Data(Bytes),
    End,
    Ping,
    Fault(Fault),
}

/// Seals the frames of one direction, or opens them.
struct Lock {
    key: LessSafeKey,
    count: u64,
}

impl Lock {
    fn new(key: &[u8; 32]) -> Box<Self> {
        let key = UnboundKey::new(&AES_256_GCM, key).expect("a key has 32 bytes");
        Box::new(Self { key: LessSafeKey::new(key), count: 0 })
    }

    fn next(&mut self) -> Nonce {
        let mut nonce = [0; 12];
        nonce[4..].copy_from_slice(&self.count.to_be_bytes());
        self.count += 1;
        Nonce::assume_unique_for_key(nonce)
    }
}

/// The keys of a stream that the machine `from` opened to `to` with this ticket: that of what it says, and that of what
/// it hears.
pub fn keys(fresh: &[u8; 32], from: &str, to: &str, ticket: &str) -> anyhow::Result<([u8; 32], [u8; 32])> {
    seal::pair(fresh, None, &format!("{LABEL}\n{from}\n{to}\n{ticket}"))
}

pub struct Writer<W> {
    to: W,
    lock: Option<Box<Lock>>,
    /// The frame on its way, and how much of it is gone: whoever waited for the rest may have stopped.
    frame: Vec<u8>,
    gone: usize,
}

impl<W: AsyncWrite + Unpin> Writer<W> {
    /// Without a key, for a program of this machine.
    pub fn new(to: W, key: Option<&[u8; 32]>) -> Self {
        Self { to, lock: key.map(Lock::new), frame: Vec::new(), gone: 0 }
    }

    async fn send(&mut self, kind: u8, body: &[u8]) -> io::Result<()> {
        self.rest().await?;
        let length = 1 + body.len() + if self.lock.is_some() { TAG } else { 0 };
        let head = (length as u32).to_be_bytes();
        self.frame.clear();
        self.frame.extend(head);
        self.frame.push(kind);
        self.frame.extend_from_slice(body);
        if let Some(lock) = &mut self.lock {
            let nonce = lock.next();
            let tag = lock.key.seal_in_place_separate_tag(nonce, Aad::from(head), &mut self.frame[4..]);
            self.frame.extend_from_slice(tag.map_err(|_| io::Error::other("a frame could not be sealed"))?.as_ref());
        }
        self.gone = 0;
        self.rest().await
    }

    async fn rest(&mut self) -> io::Result<()> {
        while self.gone < self.frame.len() {
            match self.to.write(&self.frame[self.gone..]).await? {
                0 => return Err(io::ErrorKind::WriteZero.into()),
                more => self.gone += more,
            }
        }
        self.to.flush().await
    }

    pub async fn data(&mut self, bytes: &[u8]) -> io::Result<()> {
        for part in bytes.chunks(LARGEST) {
            self.send(DATA, part).await?;
        }
        Ok(())
    }

    pub async fn end(&mut self) -> io::Result<()> {
        self.send(END, &[]).await
    }

    pub async fn ping(&mut self) -> io::Result<()> {
        self.send(PING, &[]).await
    }

    /// The last thing that is said. Whoever does not take it in time finds the stream cut.
    pub async fn fault(&mut self, fault: &Fault) {
        let mut body = vec![fault.code];
        body.extend(fault.why.bytes().take(LARGEST / 2));
        let _ = timeout(FAREWELL, self.send(FAULT, &body)).await;
        self.close().await;
    }

    pub async fn close(&mut self) {
        let _ = timeout(FAREWELL, self.to.shutdown()).await;
    }
}

pub struct Reader<R> {
    from: R,
    lock: Option<Box<Lock>>,
}

impl<R: AsyncRead + Unpin> Reader<R> {
    pub fn new(from: R, key: Option<&[u8; 32]>) -> Self {
        Self { from, lock: key.map(Lock::new) }
    }

    /// The next frame. Dropped half way, it loses what it read: whoever waits for something else beside it keeps it.
    pub async fn next(&mut self) -> anyhow::Result<Frame> {
        let mut head = [0; 4];
        let cut = |error: io::Error| match error.kind() {
            io::ErrorKind::UnexpectedEof => anyhow!("it was cut"),
            _ => anyhow!(error),
        };
        let lost = |_| anyhow!("the other side said nothing for {} s", LOST.as_secs());
        timeout(LOST, self.from.read_exact(&mut head)).await.map_err(lost)?.map_err(cut)?;
        let (length, over) = (u32::from_be_bytes(head) as usize, if self.lock.is_some() { TAG } else { 0 });
        anyhow::ensure!((1 + over..=1 + LARGEST + over).contains(&length), "a frame has a wrong length");
        let mut body = vec![0; length];
        timeout(LOST, self.from.read_exact(&mut body)).await.map_err(lost)?.map_err(cut)?;
        if let Some(lock) = &mut self.lock {
            let nonce = lock.next();
            let opened = lock.key.open_in_place(nonce, Aad::from(head), &mut body);
            opened.map_err(|_| anyhow!("a frame was changed on its way"))?;
            body.truncate(length - TAG);
        }
        let body = Bytes::from(body);
        Ok(match body[0] {
            DATA => Frame::Data(body.slice(1..)),
            END => Frame::End,
            PING => Frame::Ping,
            FAULT if body.len() > 1 => Frame::Fault(Fault::new(body[1], String::from_utf8_lossy(&body[2..]))),
            _ => anyhow::bail!("a frame is of no kind that this Boite knows"),
        })
    }
}

/// Where a direction comes from: frames, or the bytes themselves.
pub enum Source<R> {
    Frames(Reader<R>),
    Bytes(R),
}

pub enum Sink<W> {
    Frames(Writer<W>),
    Bytes(W),
}

impl<R: AsyncRead + Unpin> Source<R> {
    async fn next(&mut self) -> anyhow::Result<Frame> {
        match self {
            Self::Frames(frames) => frames.next().await,
            Self::Bytes(from) => {
                let mut bytes = vec![0; LARGEST];
                let length = from.read(&mut bytes).await?;
                bytes.truncate(length);
                Ok(if length == 0 { Frame::End } else { Frame::Data(bytes.into()) })
            }
        }
    }
}

impl<W: AsyncWrite + Unpin> Sink<W> {
    async fn data(&mut self, bytes: &[u8]) -> io::Result<()> {
        match self {
            Self::Frames(frames) => frames.data(bytes).await,
            Self::Bytes(to) => {
                to.write_all(bytes).await?;
                to.flush().await
            }
        }
    }

    async fn end(&mut self) -> io::Result<()> {
        match self {
            Self::Frames(frames) => frames.end().await,
            Self::Bytes(to) => to.shutdown().await,
        }
    }

    async fn ping(&mut self) -> io::Result<()> {
        match self {
            Self::Frames(frames) => frames.ping().await,
            Self::Bytes(_) => Ok(()),
        }
    }

    pub async fn fault(&mut self, fault: &Fault) {
        if let Self::Frames(frames) = self {
            frames.fault(fault).await;
        }
    }

    pub async fn close(&mut self) {
        match self {
            Self::Frames(frames) => frames.close().await,
            Self::Bytes(to) => drop(timeout(FAREWELL, to.shutdown()).await),
        }
    }
}

/// Carries one direction to its end. One frame at a time is held: who reads slowly makes the other side wait.
pub async fn carry<R, W>(from: &mut Source<R>, to: &mut Sink<W>) -> Result<(), Fault>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let broken = |error: anyhow::Error| Fault::away(format!("The stream between the two machines broke: {error:#}."));
    loop {
        let frame = {
            let mut next = std::pin::pin!(from.next());
            loop {
                tokio::select! {
                    frame = &mut next => break frame.map_err(broken)?,
                    () = sleep(QUIET) => to.ping().await.map_err(|error| broken(error.into()))?,
                }
            }
        };
        let gone = match frame {
            Frame::Data(bytes) => to.data(&bytes).await,
            Frame::End => return to.end().await.map_err(|error| broken(error.into())),
            Frame::Ping => to.ping().await,
            Frame::Fault(fault) => return Err(fault),
        };
        gone.map_err(|error| broken(error.into()))?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::duplex;

    async fn read(bytes: &[u8], key: Option<&[u8; 32]>) -> (Vec<u8>, String) {
        let (mut from, mut said) = (Reader::new(bytes, key), vec![]);
        loop {
            match from.next().await {
                Ok(Frame::Data(bytes)) => said.extend_from_slice(&bytes),
                Ok(Frame::End) => return (said, "end".into()),
                Ok(Frame::Ping) => {}
                Ok(Frame::Fault(fault)) => return (said, fault.why),
                Err(error) => return (said, error.to_string()),
            }
        }
    }

    #[tokio::test]
    async fn a_frame_out_of_its_turn_ends_the_stream() {
        let (own, other) = keys(&[7; 32], "a", "b", "ticket").unwrap();
        assert_ne!(own, other);
        let mut frames: Vec<Vec<u8>> = vec![];
        for body in ["one", "two"] {
            let mut to = Writer::new(vec![], Some(&own));
            to.lock.as_mut().unwrap().count = frames.len() as u64;
            to.data(body.as_bytes()).await.unwrap();
            assert_eq!(to.to.len(), 4 + 1 + 3 + TAG);
            frames.push(to.to);
        }
        let mut last = Writer::new(vec![], Some(&own));
        last.lock.as_mut().unwrap().count = 2;
        last.end().await.unwrap();
        let (one, two, end) = (&frames[0][..], &frames[1][..], &last.to[..]);
        let all = [one, two, end].concat();
        let mut flipped = all.clone();
        flipped[one.len() + 6] ^= 1;
        let changed = "a frame was changed on its way";
        for (bytes, key, said, how) in [
            (all.clone(), &own, "onetwo", "end"),
            (all.clone(), &other, "", changed),
            (flipped, &own, "one", changed),
            ([two, one, end].concat(), &own, "", changed),
            ([one, one, end].concat(), &own, "one", changed),
            ([one, end].concat(), &own, "one", changed),
            ([one, two].concat(), &own, "onetwo", "it was cut"),
            (all[..one.len() + 9].to_vec(), &own, "one", "it was cut"),
        ] {
            assert_eq!(read(&bytes, Some(key)).await, (said.into(), how.into()));
        }
        let mut plain = Writer::new(vec![], None);
        plain.data(b"here").await.unwrap();
        plain.fault(&Fault::new(NO_FLEET, "none")).await;
        assert_eq!(read(&plain.to, None).await, (b"here".to_vec(), "none".into()));
    }

    /// A build may say nothing for hours: each machine on the way says to the next that it is still there.
    #[tokio::test(start_paused = true)]
    async fn a_ping_goes_all_the_way() {
        let [(to_first, first), (to_second, second), (to_last, last)] = [(); 3].map(|()| duplex(1 << 10));
        for (from, to) in [(first, to_second), (second, to_last)] {
            host::task::spawn(async move {
                carry(&mut Source::Frames(Reader::new(from, None)), &mut Sink::Frames(Writer::new(to, None))).await
            });
        }
        host::task::spawn(async move {
            let mut to = Writer::new(to_first, None);
            // Before any of them would say it by itself.
            for _ in 0..10 {
                sleep(QUIET - Duration::from_secs(5)).await;
                to.ping().await.unwrap();
            }
            to.end().await.unwrap();
        });
        let (mut last, mut pings) = (Reader::new(last, None), 0);
        while let Frame::Ping = last.next().await.unwrap() {
            pings += 1;
        }
        assert_eq!(pings, 10);
    }
}
