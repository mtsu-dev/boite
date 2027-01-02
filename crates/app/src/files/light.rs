//! Pictures made light enough to go: each one alone when it is given, then all those of a box together when they weigh
//! more than one prompt takes.

use super::weight;
use api::{attachments::LARGEST, messages::Attachment};
use base64::{Engine, prelude::BASE64_STANDARD};
use image::{
    DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits,
    codecs::{
        jpeg::JpegEncoder,
        png::{CompressionType, FilterType, PngEncoder},
    },
    imageops,
    metadata::Orientation,
};
use std::{
    io::Cursor,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
};

/// The longest side that an agent is given.
const SIDE: u32 = 2000;
const QUALITY: u8 = 85;
/// One of no more than this that is not too large either goes as it is.
const LIGHT: usize = 512 << 10;
/// Over this a picture is not opened: it goes as a file.
const MOST: usize = 50 << 20;
/// What is given up to have all of them fit, the least first: a side, and how close a JPEG stays. The words of a
/// screenshot can still be read at the last one.
const STEPS: [(u32, u8); 8] =
    [(2000, 75), (2000, 65), (1800, 60), (1600, 60), (1440, 55), (1280, 55), (1280, 45), (1280, 35)];
/// The sides that one with holes is tried at before it loses them.
const HOLED: [u32; 3] = [2000, 1600, 1280];

/// A picture as it goes.
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    pub bytes: Vec<u8>,
    pub format: ImageFormat,
}

/// Two at a time: an open picture is a hundred megabytes, and a person gives fifty at once.
static LANES: [Mutex<()>; 2] = [const { Mutex::new(()) }; 2];

/// Nothing comes of one that is made wrong: what reads it may fail.
fn in_turn<T>(work: impl FnOnce() -> Option<T>) -> Option<T> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let _held = LANES[NEXT.fetch_add(1, Relaxed) % LANES.len()].lock();
    catch_unwind(AssertUnwindSafe(work)).ok().flatten()
}

/// One from a file, unless it is to go as it is.
pub fn alone(bytes: &[u8]) -> Option<Made> {
    // What is no picture does not wait for those that are.
    if bytes.len() > MOST || image::guess_format(bytes).is_err() || is_light(bytes) {
        return None;
    }
    in_turn(|| {
        let (picture, format) = opened(bytes)?;
        let fits = picture.width().max(picture.height()) <= SIDE;
        // Drawn again, a small one can be heavier than it was.
        lighter(&picture, format != ImageFormat::Jpeg).filter(|made| !fits || made.bytes.len() < bytes.len())
    })
}

/// Whether it is no heavier and no larger than what goes as it is, by its head: to open it takes a while.
fn is_light(bytes: &[u8]) -> bool {
    let size = || ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok();
    bytes.len() <= LIGHT && size().is_some_and(|(width, height)| width.max(height) <= SIDE)
}

/// One that was copied, which is in no format yet.
pub fn copied(picture: DynamicImage) -> Option<Made> {
    in_turn(|| lighter(&picture, true))
}

/// One that was copied, as it is and with no wait: for a window that goes before it was made lighter.
pub fn at_once(picture: &DynamicImage) -> Option<Vec<u8>> {
    let quick = |picture: &DynamicImage| {
        let mut bytes = Vec::new();
        let how = PngEncoder::new_with_quality(&mut bytes, CompressionType::Fast, FilterType::Up);
        picture.write_with_encoder(how).ok()?;
        Some(bytes)
    };
    // The next window would not open one that is over this.
    quick(picture).and_then(|bytes| if bytes.len() > MOST { quick(&within(picture, SIDE)) } else { Some(bytes) })
}

/// The lightest way to send a picture at the size an agent is given. Its holes stay, unless they make it too heavy.
fn lighter(picture: &DynamicImage, can_be_png: bool) -> Option<Made> {
    let small = within(picture, SIDE);
    let png = if can_be_png { png(&small) } else { None };
    match png {
        Some(png) if png.bytes.len() <= LIGHT || holed(&small) && png.bytes.len() as u64 <= LARGEST => Some(png),
        png => {
            let both = png.into_iter().chain(jpeg(&small, QUALITY));
            both.min_by_key(|made| made.bytes.len())
        }
    }
}

/// What is in these bytes, the way up it is looked at. Not one that moves, which would stop.
fn opened(bytes: &[u8]) -> Option<(DynamicImage, ImageFormat)> {
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    let format = reader.format().filter(|format| *format != ImageFormat::Gif)?;
    let mut decoder = reader.into_decoder().ok()?;
    // A small file can say that it is a picture of any size.
    let mut limits = Limits::default();
    limits.reserve(decoder.total_bytes()).ok()?;
    decoder.set_limits(limits).ok()?;
    let turn = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut picture = DynamicImage::from_decoder(decoder).ok()?;
    picture.apply_orientation(turn);
    Some((picture, format))
}

fn within(picture: &DynamicImage, side: u32) -> DynamicImage {
    if picture.width().max(picture.height()) <= side {
        return picture.clone();
    }
    picture.resize(side, side, imageops::FilterType::CatmullRom)
}

/// Whether something would show through it.
fn holed(picture: &DynamicImage) -> bool {
    picture.color().has_alpha() && picture.to_rgba8().pixels().any(|point| point.0[3] < u8::MAX)
}

fn png(picture: &DynamicImage) -> Option<Made> {
    let mut bytes = Vec::new();
    let how = PngEncoder::new_with_quality(&mut bytes, CompressionType::Default, FilterType::Adaptive);
    if holed(picture) {
        picture.to_rgba8().write_with_encoder(how).ok()?;
    } else {
        picture.to_rgb8().write_with_encoder(how).ok()?;
    }
    Some(Made { bytes, format: ImageFormat::Png })
}

/// On white, where it has holes.
fn jpeg(picture: &DynamicImage, quality: u8) -> Option<Made> {
    let mut bytes = Vec::new();
    let how = JpegEncoder::new_with_quality(&mut bytes, quality);
    if holed(picture) {
        let mut picture = picture.to_rgba8();
        for point in picture.pixels_mut() {
            let seen = u16::from(point.0[3]);
            let on_white = |ink: u8| ((u16::from(ink) * seen + 255 * (255 - seen)) / 255) as u8;
            point.0 = [on_white(point.0[0]), on_white(point.0[1]), on_white(point.0[2]), u8::MAX];
        }
        DynamicImage::from(picture).to_rgb8().write_with_encoder(how).ok()?;
    } else {
        picture.to_rgb8().write_with_encoder(how).ok()?;
    }
    Some(Made { bytes, format: ImageFormat::Jpeg })
}

/// The name of what became another format.
pub fn renamed(name: &str, format: ImageFormat) -> String {
    let stem = name.rsplit_once('.').map(|(stem, _)| stem).filter(|stem| !stem.is_empty()).unwrap_or(name);
    format!("{stem}.{}", format.extensions_str().first().unwrap_or(&"png"))
}

/// A picture of a box that is too heavy: what it weighs now, and what it was when it came.
#[derive(Clone, Debug)]
pub struct Held {
    pub number: u64,
    pub weight: u64,
    pub came: Arc<Attachment>,
}

/// Has these take no more than `room` together, or as close to it as can be. Those lighter than their share stay as they
/// are, and each of the others is made from what it was when it came. Says of each what it became.
pub fn together(held: Vec<Held>, room: u64) -> Vec<(u64, Option<Attachment>)> {
    let mut weights: Vec<_> = held.iter().map(|one| one.weight).collect();
    let mut made = vec![None; held.len()];
    let mut open: Vec<_> = (0..held.len()).collect();
    while weights.iter().sum::<u64>() > room {
        let fixed: u64 = (0..held.len()).filter(|at| !open.contains(at)).map(|at| weights[at]).sum();
        let share = share(open.iter().map(|at| weights[*at]).collect(), room.saturating_sub(fixed));
        let over: Vec<_> = open.iter().copied().filter(|at| weights[*at] > share).collect();
        if over.is_empty() {
            break;
        }
        for at in over {
            if let Some(file) =
                in_turn(|| fitted(&held[at].came, share)).filter(|file| weight(&file.data) < weights[at])
            {
                weights[at] = weight(&file.data);
                made[at] = Some(file);
            }
            // It can do no better: the others make room for it.
            if weights[at] > share {
                open.retain(|one| *one != at);
            }
        }
    }
    held.iter().map(|one| one.number).zip(made).collect()
}

/// What each may weigh at most for all of them to fit, once those that weigh less left the rest of theirs.
fn share(mut weights: Vec<u64>, room: u64) -> u64 {
    weights.sort_unstable();
    let (mut room, mut count) = (room, weights.len() as u64);
    for weight in weights {
        if weight > room / count {
            return room / count;
        }
        (room, count) = (room - weight, count - 1);
    }
    u64::MAX
}

/// The closest copy of a picture that weighs no more than `most`, or the lightest one.
fn fitted(came: &Attachment, most: u64) -> Option<Attachment> {
    let (picture, _) = opened(&BASE64_STANDARD.decode(&came.data).ok()?)?;
    let mut lightest: Option<Made> = None;
    let mut fits = |made: Option<Made>| {
        let made = made?;
        let fits = made.bytes.len() as u64 <= most;
        if lightest.as_ref().is_none_or(|known| made.bytes.len() < known.bytes.len()) {
            lightest = Some(made.clone());
        }
        fits.then_some(made)
    };
    let holes = if holed(&picture) { &HOLED[..] } else { &[] };
    let mut best = holes.iter().find_map(|side| fits(png(&within(&picture, *side))));
    if best.is_none() {
        // They only get lighter along the list.
        let (mut low, mut high) = (0, STEPS.len());
        while low < high {
            let middle = usize::midpoint(low, high);
            let (side, quality) = STEPS[middle];
            match fits(jpeg(&within(&picture, side), quality)) {
                Some(made) => (best, high) = (Some(made), middle),
                None => low = middle + 1,
            }
        }
    }
    let Made { bytes, format } = best.or(lightest)?;
    Some(Attachment {
        kind: came.kind,
        mime_type: format.to_mime_type().into(),
        data: BASE64_STANDARD.encode(bytes),
        name: came.name.as_ref().map(|name| renamed(name, format)),
    })
}

/// Whether one can be made lighter: not one that moves.
pub fn can(file: &Attachment) -> bool {
    file.mime_type != ImageFormat::Gif.to_mime_type()
}

#[cfg(test)]
mod tests;
