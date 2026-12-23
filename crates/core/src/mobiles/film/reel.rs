//! What there is of a film: everything since its last whole picture.

use super::scrcpy::{Piece, codec};
use crate::token;
use api::mobiles::{After, Chunk, Picture, Size};
use base64::prelude::{BASE64_STANDARD, Engine};
use std::time::Instant;

/// How much is kept since the last whole picture, in bytes.
const KEPT: usize = 8 << 20;

/// What there is to see.
#[derive(Default)]
pub struct Reel {
    pub end: Option<End>,
    /// scrcpy listens.
    pub is_connected: bool,
    /// The screen as the device is made, whichever way it is held.
    pub screen: Option<Size>,
    /// Another one each time the film begins again.
    pub id: String,
    pub size: Option<Size>,
    setup: Vec<u8>,
    codec: Option<String>,
    /// All since the last whole picture.
    chunks: Vec<Chunk>,
    bytes: usize,
    seq: u64,
}

pub struct End {
    pub at: Instant,
    /// `None` when somebody ended it.
    pub why: Option<String>,
}

impl Reel {
    pub fn picture(&self) -> Option<Picture> {
        let (size, screen) = (self.size?, self.screen?);
        let codec = self.codec.clone().filter(|_| !self.chunks.is_empty())?;
        Some(Picture { id: self.id.clone(), codec, size, screen: held(screen, size) })
    }

    pub fn news(&self, after: Option<&After>) -> impl Iterator<Item = &Chunk> {
        let seen = after.filter(|after| after.id == self.id).map_or(0, |after| after.seq);
        self.chunks.iter().filter(move |chunk| chunk.seq > seen)
    }

    pub fn take(&mut self, piece: Piece) {
        match piece {
            Piece::Begin(size) => {
                self.id = token::id::<8>("");
                self.size = Some(size);
                (self.codec, self.bytes) = (None, 0);
                self.setup.clear();
                self.chunks.clear();
            }
            Piece::Setup(bytes) => (self.codec, self.setup) = (codec(&bytes), bytes),
            Piece::Picture { is_whole, at, bytes } => {
                if is_whole {
                    self.bytes = 0;
                    self.chunks.clear();
                }
                self.bytes += bytes.len();
                // One that is not whole says nothing without all that came before it.
                if !is_whole && (self.chunks.is_empty() || self.bytes > KEPT) {
                    return;
                }
                // A player may begin with any whole picture.
                let bytes = if is_whole { [&self.setup[..], &bytes].concat() } else { bytes };
                self.seq += 1;
                self.chunks.push(Chunk {
                    seq: self.seq,
                    key: is_whole,
                    pts: at,
                    base64: BASE64_STANDARD.encode(bytes),
                });
            }
        }
    }
}

/// The screen the way the device is held, which its film shows.
pub fn held(screen: Size, film: Size) -> Size {
    let is_wide = |size: Size| size.width > size.height;
    if is_wide(screen) == is_wide(film) { screen } else { Size { width: screen.height, height: screen.width } }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TALL: Size = Size { width: 1080, height: 2400 };
    const WIDE: Size = Size { width: 1280, height: 576 };

    #[test]
    fn a_player_begins_with_any_whole_picture() {
        let mut reel = Reel { screen: Some(TALL), ..Reel::default() };
        let picture = |is_whole, byte| Piece::Picture { is_whole, at: 0, bytes: vec![byte; 3] };
        reel.take(Piece::Begin(WIDE));
        reel.take(Piece::Setup(vec![0, 0, 1, 0x67, 0x42, 0xc0, 0x1f]));
        // Nothing can be made of a part of a picture.
        reel.take(picture(false, 1));
        assert!(reel.picture().is_none());
        reel.take(picture(true, 2));
        reel.take(picture(false, 3));
        let shown = reel.picture().unwrap();
        assert_eq!((&*shown.codec, shown.screen), ("avc1.42c01f", Size { width: 2400, height: 1080 }));
        assert_eq!(BASE64_STANDARD.decode(&reel.chunks[0].base64).unwrap()[3..], [0x67, 0x42, 0xc0, 0x1f, 2, 2, 2]);
        let seen = |id: &str, seq| {
            let after = After { id: id.into(), seq };
            reel.news(Some(&after)).map(|chunk| chunk.seq).collect::<Vec<_>>()
        };
        assert_eq!((seen(&shown.id, 1), seen(&shown.id, 2), seen("another", 2)), (vec![2], vec![], vec![1, 2]));
        // What a slow client has not seen is gone with the next whole picture.
        reel.take(picture(true, 4));
        assert_eq!(reel.chunks.len(), 1);
        // Past what is kept, there is nothing until the next one.
        reel.take(Piece::Picture { is_whole: false, at: 0, bytes: vec![0; KEPT] });
        reel.take(picture(false, 5));
        assert_eq!(reel.chunks.len(), 1);
    }
}
