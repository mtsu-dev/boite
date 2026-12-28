//! The films of macOS, read by AVFoundation. It waits as long as it likes, so it is asked on a thread of its own and
//! left there when it does not answer.

#![expect(unsafe_code, reason = "the frameworks of the system are declared unsafe; each block says why it is sound")]

#[path = "seen.rs"]
mod seen;
#[cfg(test)]
#[path = "tests.rs"]
mod tests;

use super::{Frame, Head, Reel};
use objc2::{
    rc::{Retained, autoreleasepool},
    runtime::AnyObject,
};
use objc2_av_foundation::{
    AVAssetReader, AVAssetReaderStatus, AVAssetReaderTrackOutput, AVAssetTrack, AVMediaTypeVideo, AVURLAsset,
};
use objc2_core_media::{CMSampleBuffer, CMTime, CMTimeRange, kCMTimePositiveInfinity};
use objc2_core_video::{
    CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight, CVPixelBufferGetWidth,
    CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress, kCVPixelBufferHeightKey,
    kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey, kCVPixelFormatType_32BGRA,
};
use objc2_foundation::{NSDictionary, NSError, NSNumber, NSString, NSURL};
use seen::{PATIENCE, Pair, SLOW, Source, seen, whole, within};
use std::{
    path::{Path, PathBuf},
    slice,
    sync::mpsc::{Receiver, Sender, channel},
    thread,
};

const UNREAD: &str = "macOS cannot read this film.";
/// Parts of a second that a place in a film is told in.
const PARTS: i32 = 1_000_000;

enum Ask {
    Next,
    To(f64),
}

type Told = Result<Option<Frame>, String>;

/// The film as the window has it.
struct Apart {
    asks: Sender<Ask>,
    told: Receiver<Told>,
    /// Why it gives nothing more: an answer that comes too late is that of another question.
    lost: Option<String>,
}

pub fn open(path: &Path, most: u32) -> Result<(Head, Box<dyn Reel>), String> {
    let (asks, asked) = channel();
    let (tells, told) = channel();
    let (opens, opened) = channel();
    let path = path.to_path_buf();
    let reads = move || match autoreleasepool(|_| Film::new(path, most)) {
        Ok((head, mut film)) => {
            let _ = opens.send(Ok(head));
            for ask in asked {
                if tells.send(autoreleasepool(|_| film.answer(&ask))).is_err() {
                    break;
                }
            }
        }
        Err(why) => {
            let _ = opens.send(Err(why));
        }
    };
    thread::Builder::new().name("film".into()).spawn(reads).map_err(|why| why.to_string())?;
    let head = opened.recv_timeout(PATIENCE).map_err(|_| SLOW)??;
    Ok((head, Box::new(Apart { asks, told, lost: None })))
}

impl Apart {
    fn ask(&mut self, ask: Ask) -> Told {
        if let Some(why) = &self.lost {
            return Err(why.clone());
        }
        // One that is gone answers no more, which is seen at once.
        let _ = self.asks.send(ask);
        self.told.recv_timeout(PATIENCE).unwrap_or_else(|_| Err(SLOW.into())).inspect_err(|why| {
            self.lost = Some(why.clone());
        })
    }
}

impl Reel for Apart {
    fn next(&mut self) -> Told {
        self.ask(Ask::Next)
    }

    fn to(&mut self, second: f64) -> Result<(), String> {
        self.ask(Ask::To(second)).map(|_| ())
    }
}

/// How the points of a film are to be turned to be seen: by quarters, and as in a mirror.
#[derive(Clone, Copy)]
struct Turn {
    /// Its rows are seen as columns.
    is_aside: bool,
    /// Whether its columns, and its rows, are read from their end.
    from_end: [bool; 2],
}

struct Film {
    asset: Retained<AVURLAsset>,
    track: Retained<AVAssetTrack>,
    turn: Turn,
    /// Of a picture as it is given back.
    size: [usize; 2],
    reading: Option<(Retained<AVAssetReader>, Retained<AVAssetReaderTrackOutput>)>,
    ahead: Pair<Retained<CMSampleBuffer>>,
}

fn said(error: &NSError) -> String {
    format!("{UNREAD} {}", error.localizedDescription())
}

impl Film {
    fn new(path: PathBuf, most: u32) -> Result<(Head, Self), String> {
        let path = whole(&path)?;
        let url = NSURL::from_file_path(path).ok_or(UNREAD)?;
        // SAFETY: there are no options, whose kinds could be wrong.
        let asset = unsafe { AVURLAsset::URLAssetWithURL_options(&url, None) };
        // SAFETY: the name is one of the system's own. This waits for the file, on a thread that may.
        #[expect(deprecated, reason = "what takes its place answers on another thread, and this one is there to wait")]
        let tracks = unsafe { asset.tracksWithMediaType(AVMediaTypeVideo.ok_or(UNREAD)?) };
        let track = tracks.firstObject().ok_or("macOS finds no picture in this film that it can read.")?;
        // SAFETY: these only tell of what was read.
        let (natural, by, seconds) =
            unsafe { (track.naturalSize(), track.preferredTransform(), asset.duration().seconds()) };
        let is_aside = by.b.abs() > by.a.abs();
        let from_end = if is_aside { [by.b < 0.0, by.c < 0.0] } else { [by.a < 0.0, by.d < 0.0] };
        let mut size = [natural.width, natural.height].map(|side| side.abs().round().max(1.0) as u32);
        if is_aside {
            size.reverse();
        }
        let head = Head { size, seconds: if seconds.is_finite() { seconds.max(0.0) } else { 0.0 } };
        let size = within(size, most.max(1)).map(|side| side as usize);
        let turn = Turn { is_aside, from_end };
        let mut film = Self { asset, track, turn, size, reading: None, ahead: [None, None] };
        film.from(0.0)?;
        film.ahead[0] = film.read()?;
        if film.ahead[0].is_none() {
            return Err("This film has no picture.".into());
        }
        Ok((head, film))
    }

    fn answer(&mut self, ask: &Ask) -> Told {
        if let Ask::To(second) = ask {
            self.ahead = [None, None];
            self.ahead = seen(self, *second)?;
            return Ok(None);
        }
        let [first, second] = &mut self.ahead;
        let shot = match first.take().or_else(|| second.take()) {
            Some(shot) => Some(shot),
            None => self.read()?,
        };
        shot.map(|(at, shot)| self.frame(at, &shot)).transpose()
    }

    /// Copies a picture as it is seen.
    fn frame(&self, at: f64, shot: &CMSampleBuffer) -> Result<Frame, String> {
        // SAFETY: only one with a picture is kept, and it holds it.
        let picture = unsafe { shot.image_buffer() }.ok_or(UNREAD)?;
        // SAFETY: what is locked is let go of below, and only read in between.
        if unsafe { CVPixelBufferLockBaseAddress(&picture, CVPixelBufferLockFlags::ReadOnly) } != 0 {
            return Err(UNREAD.into());
        }
        let from = [CVPixelBufferGetWidth(&picture), CVPixelBufferGetHeight(&picture)];
        let (row, begin) = (CVPixelBufferGetBytesPerRow(&picture), CVPixelBufferGetBaseAddress(&picture));
        let rgba = (!begin.is_null() && row >= from[0] * 4 && !from.contains(&0)).then(|| {
            // SAFETY: it is that large, and stays where it is while it is locked.
            let bytes = unsafe { slice::from_raw_parts(begin.cast::<u8>(), row * from[1]) };
            self.turn.turned(bytes, row, from, self.size)
        });
        // SAFETY: it was locked above, in the same way.
        unsafe { CVPixelBufferUnlockBaseAddress(&picture, CVPixelBufferLockFlags::ReadOnly) };
        Ok(Frame { at, size: self.size, rgba: rgba.ok_or(UNREAD)? })
    }
}

impl Turn {
    /// The points as they are seen, in red, green and blue. They come in blue, green and red, in rows of `row` bytes.
    fn turned(self, bytes: &[u8], row: usize, from: [usize; 2], to: [usize; 2]) -> Vec<u8> {
        // Where each column that is seen is read, and each row: one of them says the row it is in, the other its place there.
        let places = |side: usize| -> Vec<usize> {
            let own = if self.is_aside { 1 - side } else { side };
            let step = [4, row][own];
            let place = |nth: usize| {
                let nth = nth * from[own] / to[side];
                step * if self.from_end[own] { from[own] - 1 - nth } else { nth }
            };
            (0..to[side]).map(place).collect()
        };
        let (columns, rows) = (places(0), places(1));
        let mut rgba = Vec::with_capacity(to[0] * to[1] * 4);
        for down in rows {
            for along in &columns {
                let at = down + along;
                rgba.extend_from_slice(&[bytes[at + 2], bytes[at + 1], bytes[at], 255]);
            }
        }
        rgba
    }
}

impl Source for Film {
    type Shot = Retained<CMSampleBuffer>;

    /// One reader reads a film once, from one place on.
    fn from(&mut self, second: f64) -> Result<(), String> {
        self.end();
        let mut coded = self.size;
        if self.turn.is_aside {
            coded.reverse();
        }
        let [wide, tall] = coded.map(NSNumber::new_usize);
        let kind = NSNumber::new_u32(kCVPixelFormatType_32BGRA);
        // SAFETY: the system has these names from its start to its end.
        let names: [&NSString; 3] = unsafe {
            [
                kCVPixelBufferPixelFormatTypeKey.as_ref(),
                kCVPixelBufferWidthKey.as_ref(),
                kCVPixelBufferHeightKey.as_ref(),
            ]
        };
        let values: [&AnyObject; 3] = [&kind, &wide, &tall];
        let asks = NSDictionary::<NSString, AnyObject>::from_slices(&names, &values);
        // SAFETY: what is asked for has the kinds that these names want, and the reader begins once it has its place.
        unsafe {
            let reader = AVAssetReader::assetReaderWithAsset_error(&self.asset).map_err(|error| said(&error))?;
            let gives =
                AVAssetReaderTrackOutput::assetReaderTrackOutputWithTrack_outputSettings(&self.track, Some(&asks));
            gives.setAlwaysCopiesSampleData(false);
            if !reader.canAddOutput(&gives) {
                return Err(UNREAD.into());
            }
            reader.addOutput(&gives);
            let start = CMTime::with_seconds(second, PARTS);
            reader.setTimeRange(CMTimeRange { start, duration: kCMTimePositiveInfinity });
            if !reader.startReading() {
                return Err(reader.error().map_or_else(|| UNREAD.into(), |error| said(&error)));
            }
            self.reading = Some((reader, gives));
        }
        Ok(())
    }

    fn read(&mut self) -> Result<Option<(f64, Self::Shot)>, String> {
        let Some((reader, gives)) = &self.reading else { return Ok(None) };
        loop {
            // SAFETY: the reader has begun.
            let Some(shot) = (unsafe { gives.copyNextSampleBuffer() }) else { break };
            // SAFETY: these only tell of what was read.
            let (at, has) = unsafe { (shot.presentation_time_stamp().seconds(), shot.image_buffer().is_some()) };
            // Some only mark a place.
            if has && at.is_finite() {
                return Ok(Some((at.max(0.0), shot)));
            }
        }
        // SAFETY: these only tell how it ended.
        match unsafe { (reader.status(), reader.error()) } {
            (AVAssetReaderStatus::Failed, error) => Err(error.map_or_else(|| UNREAD.into(), |error| said(&error))),
            _ => Ok(None),
        }
    }
}

impl Film {
    fn end(&mut self) {
        if let Some((reader, _)) = self.reading.take() {
            // SAFETY: it has begun, and is asked nothing after this.
            unsafe { reader.cancelReading() };
        }
    }
}

impl Drop for Film {
    fn drop(&mut self) {
        self.end();
    }
}
