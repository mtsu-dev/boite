//! The words of scrcpy, the program that films the screen of an Android device and touches it. Its version is the one
//! of the jar that comes with Boite, and no other. Every number is big-endian.

use anyhow::{Result, bail, ensure};
use api::mobiles::{Copy, Key, Size, Touch};
use tokio::io::{AsyncRead, AsyncReadExt as _};

const VERSION: &str = "5.0.1";
/// What runs on the device.
pub const JAR: &[u8] = include_bytes!("../../../../packages/core/vendor/scrcpy/scrcpy-server-v5.0.1.jar");
pub const NAME: &str = "scrcpy-server-v5.0.1.jar";
/// Where it is on the device. That of another scrcpy has another name.
pub const PLACE: &str = "/data/local/tmp/boite-scrcpy-server-v5.0.1.jar";

const H264: u32 = 0x6832_3634;
/// The longest text it types at once, and the longest its clipboard takes, in bytes.
const TYPED: usize = 300;
pub const COPIED: usize = (1 << 18) - 14;
/// The longest it says, and a picture far longer than any: past them, both sides do not speak of the same thing.
const SAID: usize = 1 << 18;
const LARGEST: usize = 16 << 20;

/// The words that start it, for `adb`. It connects twice to `socket`, for its film and for what it is told.
pub fn start(id: &str, size: u32, bits: u32) -> Vec<String> {
    let (class, id) = (format!("CLASSPATH={PLACE}"), format!("scid={id}"));
    let (size, bits) = (format!("max_size={size}"), format!("video_bit_rate={bits}"));
    let words = [
        "shell",
        &class,
        "app_process",
        "/",
        "com.genymobile.scrcpy.Server",
        VERSION,
        &id,
        "log_level=info",
        "audio=false",
        "control=true",
        "video_codec=h264",
        &size,
        &bits,
        "max_fps=60",
        // Whoever comes later sees nothing before the next whole picture: there is one every two seconds.
        "video_codec_options=i-frame-interval:int=2",
        // What is copied on the device stays there until somebody asks.
        "clipboard_autosync=false",
        "send_device_meta=false",
        "cleanup=true",
    ];
    words.map(String::from).to_vec()
}

/// What it connects to, which `adb` leads to this machine.
pub fn socket(id: &str) -> String {
    format!("localabstract:scrcpy_{id}")
}

/// What Android calls a key. Turning the device is none.
pub fn code(key: Key) -> Option<u32> {
    Some(match key {
        Key::Back => 4,
        Key::Home => 3,
        Key::Recents => 187,
        Key::Enter => 66,
        Key::Backspace => 67,
        Key::Power => 26,
        Key::Tab => 61,
        Key::Delete => 112,
        Key::Up => 19,
        Key::Down => 20,
        Key::Left => 21,
        Key::Right => 22,
        Key::Rotate => return None,
    })
}

/// A place in the film, with the size of the film: one of an older size is ignored.
#[derive(Clone, Copy)]
pub struct Spot {
    pub x: u32,
    pub y: u32,
    pub of: Size,
}

impl Spot {
    fn bytes(self) -> [u8; 12] {
        let [x, y] = [self.x, self.y].map(u32::to_be_bytes);
        let [width, height] = [self.of.width, self.of.height].map(|side| (side as u16).to_be_bytes());
        [&x[..], &y, &width, &height].concat().try_into().expect("two times 4 and two times 2")
    }
}

/// A key is pressed and let go.
pub fn key(key: Key) -> Vec<u8> {
    let Some(code) = code(key) else { return vec![11] };
    let press = |action: u8| [&[0, action][..], &code.to_be_bytes(), &[0; 8]].concat();
    [press(0), press(1)].concat()
}

pub fn text(text: &str) -> Vec<u8> {
    let mut said = vec![];
    let mut rest = text;
    while !rest.is_empty() {
        let (piece, after) = rest.split_at(rest.floor_char_boundary(TYPED));
        said.push(1);
        said.extend((piece.len() as u32).to_be_bytes());
        said.extend(piece.as_bytes());
        rest = after;
    }
    said
}

pub fn touch(action: Touch, finger: u8, at: Spot) -> Vec<u8> {
    let (action, pressure) = match action {
        Touch::Down => (0, u16::MAX),
        Touch::Up => (1, 0),
        Touch::Move => (2, u16::MAX),
        Touch::Cancel => (3, 0),
    };
    let finger = u64::from(finger).to_be_bytes();
    [&[2, action][..], &finger, &at.bytes(), &pressure.to_be_bytes(), &[0; 8]].concat()
}

/// In notches of a wheel. Android goes up for more, where a wheel goes down.
pub fn scroll(at: Spot, dx: f64, dy: f64) -> Vec<u8> {
    let share = |notches: f64| ((notches / 16.0 * 32_768.0).round() as i16).to_be_bytes();
    [&[3][..], &at.bytes(), &share(dx), &share(-dy), &[0; 4]].concat()
}

/// Asks for its clipboard.
pub fn copied(first: Option<Copy>) -> Vec<u8> {
    let first = match first {
        None => 0,
        Some(Copy::Copy) => 1,
        Some(Copy::Cut) => 2,
    };
    vec![8, first]
}

/// Fills its clipboard. It says `number` again once that is done.
pub fn copy(number: u64, text: &str, paste: bool) -> Vec<u8> {
    let length = (text.len() as u32).to_be_bytes();
    [&[9][..], &number.to_be_bytes(), &[u8::from(paste)], &length, text.as_bytes()].concat()
}

/// What the device says beside its film.
#[derive(Debug, PartialEq)]
pub enum Said {
    Clipboard(String),
    /// Its clipboard has the text of this number.
    Took(u64),
}

pub async fn said(from: &mut (impl AsyncRead + Unpin)) -> Result<Said> {
    loop {
        match from.read_u8().await? {
            0 => {
                let length = from.read_u32().await? as usize;
                ensure!(length + 5 <= SAID, "the device sent a clipboard message of {length} bytes");
                return Ok(Said::Clipboard(String::from_utf8_lossy(&take(from, length).await?).into_owned()));
            }
            1 => return Ok(Said::Took(from.read_u64().await?)),
            // For a keyboard or a mouse that is plugged in, which there is none of.
            2 => {
                from.read_u16().await?;
                let length = from.read_u16().await?;
                take(from, length.into()).await?;
            }
            other => bail!("unknown scrcpy device message {other}"),
        }
    }
}

/// A piece of the film.
#[derive(Debug, PartialEq)]
pub enum Piece {
    /// It begins, or begins again: the device was turned.
    Begin(Size),
    /// What a player has to know before the first picture.
    Setup(Vec<u8>),
    Picture {
        is_whole: bool,
        at: u64,
        bytes: Vec<u8>,
    },
}

/// Reads what comes before the first piece.
pub async fn opening(film: &mut (impl AsyncRead + Unpin)) -> Result<()> {
    match film.read_u32().await? {
        H264 => Ok(()),
        0 => bail!("the device did not start its video (scrcpy sent no stream)"),
        1 => bail!("the device could not configure its video encoder"),
        codec => bail!("the device sent codec {codec:#x} instead of H.264"),
    }
}

pub async fn piece(film: &mut (impl AsyncRead + Unpin)) -> Result<Piece> {
    let (head, tail) = (film.read_u64().await?, film.read_u32().await?);
    if head >> 63 == 1 {
        return Ok(Piece::Begin(Size { width: head as u32, height: tail }));
    }
    let length = tail as usize;
    ensure!(length <= LARGEST, "the device sent a video packet of {length} bytes");
    let bytes = take(film, length).await?;
    if head >> 62 & 1 == 1 {
        return Ok(Piece::Setup(bytes));
    }
    Ok(Piece::Picture { is_whole: head >> 61 & 1 == 1, at: head & ((1 << 61) - 1), bytes })
}

async fn take(from: &mut (impl AsyncRead + Unpin), length: usize) -> Result<Vec<u8>> {
    let mut bytes = vec![0; length];
    from.read_exact(&mut bytes).await?;
    Ok(bytes)
}

/// What a browser calls the film, from what comes before its first picture: its profile, its limits and its level.
pub fn codec(setup: &[u8]) -> Option<String> {
    let at = setup.windows(4).position(|bytes| bytes[..3] == [0, 0, 1] && bytes[3] & 0x1f == 7)?;
    let kind: String = setup.get(at + 4..at + 7)?.iter().map(|byte| format!("{byte:02x}")).collect();
    Some(format!("avc1.{kind}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPOT: Spot = Spot { x: 10, y: 20, of: Size { width: 1080, height: 2400 } };

    #[test]
    fn what_is_told_has_its_bytes_in_place() {
        // A long text goes in pieces, and none of them ends within a letter.
        let long = "é".repeat(200);
        let said = text(&long);
        assert_eq!((said.len(), &said[..5]), (2 * 5 + 400, &[1, 0, 0, 1, 44][..]));
        assert_eq!(std::str::from_utf8(&said[5..305]).unwrap().chars().count(), 150);
        let down = touch(Touch::Down, 3, SPOT);
        assert_eq!(down[..10], [2, 0, 0, 0, 0, 0, 0, 0, 0, 3]);
        assert_eq!(down[10..24], [0, 0, 0, 10, 0, 0, 0, 20, 4, 56, 9, 96, 255, 255]);
        assert_eq!((down.len(), &touch(Touch::Up, 3, SPOT)[22..24]), (32, &[0, 0][..]));
        // As far as a wheel goes either way.
        let [down, up] = [scroll(SPOT, 0.0, 16.0), scroll(SPOT, 1.0, -16.0)];
        assert_eq!((down.len(), &down[13..17], &up[13..17]), (21, &[0, 0, 128, 0][..], &[8, 0, 127, 255][..]));
        assert_eq!(copy(7, "à", true), [9, 0, 0, 0, 0, 0, 0, 0, 7, 1, 0, 0, 0, 2, 0xc3, 0xa0]);
        assert_eq!((key(Key::Rotate), copied(Some(Copy::Cut))), (vec![11], vec![8, 2]));
        assert_eq!(key(Key::Recents).len(), 28);
    }

    #[tokio::test]
    async fn what_the_device_says_is_read() {
        let mut from = &[2, 0, 1, 0, 2, 9, 9, 0, 0, 0, 0, 2, b'h', b'i', 1, 0, 0, 0, 0, 0, 0, 0, 5, 7][..];
        assert_eq!(said(&mut from).await.unwrap(), Said::Clipboard("hi".into()));
        assert_eq!(said(&mut from).await.unwrap(), Said::Took(5));
        assert_eq!(said(&mut from).await.unwrap_err().to_string(), "unknown scrcpy device message 7");
        assert!(said(&mut &[0, 0, 4, 0, 0][..]).await.is_err(), "longer than it ever is");
    }

    #[tokio::test]
    async fn a_film_is_read_piece_by_piece() {
        let begin = [&[0x80, 0, 0, 0][..], &1080_u32.to_be_bytes(), &2400_u32.to_be_bytes()].concat();
        let setup = [&[0x40, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3][..], &[1, 2, 3]].concat();
        let whole = [&[0x20, 0, 0, 0, 0, 0, 0, 99, 0, 0, 0, 1][..], &[4]].concat();
        let film = [b"h264", &begin[..], &setup, &whole].concat();
        let mut film = &film[..];
        opening(&mut film).await.unwrap();
        assert_eq!(piece(&mut film).await.unwrap(), Piece::Begin(SPOT.of));
        assert_eq!(piece(&mut film).await.unwrap(), Piece::Setup(vec![1, 2, 3]));
        let picture = Piece::Picture { is_whole: true, at: 99, bytes: vec![4] };
        assert_eq!(piece(&mut film).await.unwrap(), picture);
        for (codec, why) in [(*b"h265", "codec 0x68323635 instead"), ([0; 4], "did not start its video")] {
            assert!(opening(&mut &codec[..]).await.unwrap_err().to_string().contains(why));
        }
        assert!(piece(&mut &[0, 0, 0, 0, 0, 0, 0, 0, 255, 0, 0, 0][..]).await.is_err(), "larger than any picture");
        let setup = [0, 0, 0, 1, 0x67, 0x42, 0xc0, 0x1f, 0xda, 0, 0, 0, 1, 0x68];
        assert_eq!(codec(&setup).as_deref(), Some("avc1.42c01f"));
        assert_eq!(codec(&[0, 0, 0, 1, 0x68, 1, 2, 3, 4]), None);
    }
}
