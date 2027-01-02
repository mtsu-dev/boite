//! A film that somebody makes and several watch: everything since its last whole picture. It is made while a client asks
//! for more, and for a moment after that.

use crate::token;
use api::mobiles::{After, Chunk, Picture, Size};
use base64::prelude::{BASE64_STANDARD, Engine};
use parking_lot::Mutex;
use std::time::{Duration, Instant};
use tokio::{
    sync::watch,
    time::{sleep, timeout},
};

/// How much is kept since the last whole picture, in bytes.
const KEPT: usize = 8 << 20;
/// How long a request waits for something new, and for a film to start. The log calls a whole second slow, and a still
/// screen would write there without end.
const NEWS: Duration = Duration::from_millis(900);
pub const OPENING: Duration = Duration::from_secs(3);
/// How long a film goes on after somebody last asked for more, so that a page that loads again finds it.
const HELD: Duration = Duration::from_secs(3);

/// A film, and whether somebody watches it.
#[derive(Default)]
pub struct Roll {
    pub reel: watch::Sender<Reel>,
    pub asked: Asked,
}

/// Until when somebody waits for more, or did.
pub struct Asked(Mutex<Instant>);

/// What there is to see.
#[derive(Default)]
pub struct Reel {
    pub end: Option<End>,
    /// The whole screen, whose pixels a hand points at. There is no picture before it is known.
    pub screen: Option<Size>,
    /// Another one each time the film begins again.
    pub id: String,
    pub size: Option<Size>,
    codec: Option<String>,
    /// All since the last whole picture.
    chunks: Vec<Chunk>,
    bytes: usize,
    seq: u64,
}

#[derive(Clone)]
pub struct End {
    pub at: Instant,
    /// `None` when somebody ended it.
    pub why: Option<String>,
}

impl Default for Asked {
    fn default() -> Self {
        Self(Mutex::new(Instant::now()))
    }
}

impl Asked {
    /// Somebody asks, and waits this long at most.
    pub fn now(&self, limit: Duration) {
        let mut until = self.0.lock();
        *until = (*until).max(Instant::now() + limit);
    }

    pub fn is_forgotten(&self) -> bool {
        self.0.lock().elapsed() >= HELD
    }

    /// Nobody asks any more.
    pub async fn forgotten(&self) {
        while !self.is_forgotten() {
            let idle = self.0.lock().elapsed();
            sleep(HELD.saturating_sub(idle)).await;
        }
    }
}

impl Roll {
    /// Only the first end counts.
    pub fn end(&self, why: Option<String>) {
        self.reel.send_if_modified(|reel| {
            let is_first = reel.end.is_none();
            if is_first {
                reel.end = Some(End { at: Instant::now(), why });
            }
            is_first
        });
    }

    /// How it ended, if it did. Whoever looks for it in the list of films next has to hold none: that list is locked
    /// first, and a film after it, never the other way round.
    pub fn ended(&self) -> Option<End> {
        self.reel.borrow().end.clone()
    }

    /// Waits for something that is not told yet.
    pub async fn wait(&self, after: Option<&After>) {
        let mut reel = self.reel.subscribe();
        let is_playing = reel.borrow().picture().is_some();
        let is_new = |reel: &Reel| match after {
            _ if reel.end.is_some() => true,
            Some(after) if is_playing => after.id != reel.id || reel.news(Some(after)).next().is_some(),
            _ => reel.picture().is_some(),
        };
        let limit = if is_playing { NEWS } else { OPENING };
        self.asked.now(limit);
        drop(timeout(limit, async { drop(reel.wait_for(is_new).await) }).await);
    }
}

impl Reel {
    pub fn picture(&self) -> Option<Picture> {
        let (size, screen) = (self.size?, self.screen?);
        let codec = self.codec.clone().filter(|_| !self.chunks.is_empty())?;
        Some(Picture { id: self.id.clone(), codec, size, screen })
    }

    pub fn news(&self, after: Option<&After>) -> impl Iterator<Item = &Chunk> {
        let seen = after.filter(|after| after.id == self.id).map_or(0, |after| after.seq);
        self.chunks.iter().filter(move |chunk| chunk.seq > seen)
    }

    /// It begins, or begins again. Without a codec, the next whole picture says which.
    pub fn begin(&mut self, size: Size, codec: Option<String>) {
        self.id = token::id::<8>("");
        self.size = Some(size);
        (self.codec, self.bytes) = (codec, 0);
        self.chunks.clear();
    }

    /// Takes the next picture. A whole one has all that a player needs to begin with it.
    pub fn add(&mut self, is_whole: bool, at: u64, bytes: &[u8]) {
        if is_whole {
            self.bytes = 0;
            self.chunks.clear();
            if self.codec.is_none() {
                self.codec = codec(bytes);
            }
        }
        self.bytes += bytes.len();
        // One that is not whole says nothing without all that came before it.
        if !is_whole && (self.chunks.is_empty() || self.bytes > KEPT) {
            return;
        }
        self.seq += 1;
        self.chunks.push(Chunk { seq: self.seq, key: is_whole, pts: at, base64: BASE64_STANDARD.encode(bytes) });
    }
}

/// What a browser calls a film of H.264, from what comes before its first picture: its profile, its limits and its
/// level.
fn codec(setup: &[u8]) -> Option<String> {
    let at = setup.windows(4).position(|bytes| bytes[..3] == [0, 0, 1] && bytes[3] & 0x1f == 7)?;
    let kind: String = setup.get(at + 4..at + 7)?.iter().map(|byte| format!("{byte:02x}")).collect();
    Some(format!("avc1.{kind}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: Size = Size { width: 1280, height: 576 };

    #[test]
    fn a_player_begins_with_any_whole_picture() {
        let mut reel = Reel { screen: Some(WIDE), ..Reel::default() };
        reel.begin(WIDE, None);
        // Nothing can be made of a part of a picture.
        reel.add(false, 0, &[1; 3]);
        assert!(reel.picture().is_none());
        let whole = [0, 0, 1, 0x67, 0x42, 0xc0, 0x1f, 2, 2, 2];
        reel.add(true, 0, &whole);
        reel.add(false, 0, &[3; 3]);
        let shown = reel.picture().unwrap();
        assert_eq!((&*shown.codec, shown.screen), ("avc1.42c01f", WIDE));
        assert_eq!(BASE64_STANDARD.decode(&reel.chunks[0].base64).unwrap(), whole);
        let seen = |id: &str, seq| {
            let after = After { id: id.into(), seq };
            reel.news(Some(&after)).map(|chunk| chunk.seq).collect::<Vec<_>>()
        };
        assert_eq!((seen(&shown.id, 1), seen(&shown.id, 2), seen("another", 2)), (vec![2], vec![], vec![1, 2]));
        // What a slow client has not seen is gone with the next whole picture.
        reel.add(true, 0, &whole);
        assert_eq!(reel.chunks.len(), 1);
        // Past what is kept, there is nothing until the next one.
        reel.add(false, 0, &vec![0; KEPT]);
        reel.add(false, 0, &[5; 3]);
        assert_eq!(reel.chunks.len(), 1);
    }

    #[test]
    fn a_codec_is_read_from_what_comes_before_the_first_picture() {
        let setup = [0, 0, 0, 1, 0x67, 0x42, 0xc0, 0x1f, 0xda, 0, 0, 0, 1, 0x68];
        assert_eq!(codec(&setup).as_deref(), Some("avc1.42c01f"));
        assert_eq!(codec(&[0, 0, 0, 1, 0x68, 1, 2, 3, 4]), None);
    }
}
