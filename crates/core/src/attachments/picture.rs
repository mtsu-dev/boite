//! What a page shows of a picture before it has it: its size, and a blur of it.

use crate::error::Result;
use api::messages::Outline;
use base64::prelude::{BASE64_STANDARD, Engine};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, metadata::Orientation};
use std::{
    fs,
    io::{self, Cursor, Read},
    path::Path,
};

/// The longer side of the copy of an image that stands in its place until it is there.
const BLUR: u32 = 16;

/// What a page shows of a file.
pub(super) fn outline(path: &Path, mime_type: &str) -> Result<Outline> {
    let bytes = Some(fs::metadata(path)?.len());
    let mut outline = Outline { data_deferred: Some(true), bytes, ..Outline::default() };
    if mime_type.starts_with("image/")
        && let Some((width, height, preview)) = picture(path)
    {
        (outline.width, outline.height, outline.preview) = (Some(width), Some(height), preview);
    }
    Ok(outline)
}

/// Every picture is read here, from its bytes: another kind of source would be a second copy of all the decoders.
pub fn reader(bytes: &[u8]) -> io::Result<ImageReader<Cursor<&[u8]>>> {
    ImageReader::new(Cursor::new(bytes)).with_guessed_format()
}

/// An image that can be drawn, and which of its sides is up.
pub(super) fn opened(bytes: &[u8]) -> Option<(impl ImageDecoder, Orientation)> {
    let mut reader = reader(bytes).ok()?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(128 << 20);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let turn = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    Some((decoder, turn))
}

/// The size of a picture in a file.
pub(super) fn sides(path: &Path) -> Option<(u32, u32)> {
    begun(|most| {
        let mut start = vec![];
        fs::File::open(path).ok()?.take(most as u64).read_to_end(&mut start).ok()?;
        Some(start)
    })
}

/// The size of a picture that is given as text.
pub fn measure(data: &str) -> Option<(u32, u32)> {
    begun(|most| BASE64_STANDARD.decode(&data.as_bytes()[..data.len().min(most)]).ok())
}

/// The size of a picture, which its start says. Only a photo may have a long description of itself first.
fn begun(start: impl Fn(usize) -> Option<Vec<u8>>) -> Option<(u32, u32)> {
    let read = |bytes: Vec<u8>| reader(&bytes).ok()?.into_dimensions().ok().or_else(|| written(&bytes));
    start(64 << 10).and_then(read).or_else(|| start(usize::MAX).and_then(read))
}

/// The size of a picture that we do not draw, or whose rest is wrong, from how it begins.
fn written(bytes: &[u8]) -> Option<(u32, u32)> {
    png(bytes).or_else(|| avif(bytes)).filter(|(width, height)| *width > 0 && *height > 0)
}

/// What the first field of a PNG says of its size.
fn png(bytes: &[u8]) -> Option<(u32, u32)> {
    let sizes = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")?;
    let number = |at: usize| Some(u32::from_be_bytes(sizes.get(at..at + 4)?.try_into().ok()?));
    Some((number(0)?, number(4)?))
}

/// What a still AVIF says of its size, the way round it is drawn.
fn avif(bytes: &[u8]) -> Option<(u32, u32)> {
    bytes.get(4..12).filter(|kind| *kind == b"ftypavif")?;
    let within = |bytes, kind: &[u8]| boxes(bytes).find(|(name, _)| *name == kind).map(|(_, inside)| inside);
    let all = within(within(within(bytes, b"meta")?.get(4..)?, b"iprp")?, b"ipco")?;
    let named = |kind: &'static [u8]| boxes(all).filter(move |(name, _)| *name == kind).map(|(_, inside)| inside);
    let mut sizes = named(b"ispe");
    // One made of tiles has their size too.
    let (Some(size), None) = (sizes.next(), sizes.next()) else { return None };
    let number = |at: usize| Some(u32::from_be_bytes(size.get(at..at + 4)?.try_into().ok()?));
    let (width, height) = (number(4)?, number(8)?);
    let lies = named(b"irot").any(|turn| turn.first().is_some_and(|turn| turn % 2 == 1));
    Some(if lies { (height, width) } else { (width, height) })
}

/// The boxes that a film or a picture of that family is made of, each with its name.
fn boxes(mut rest: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    std::iter::from_fn(move || {
        let length = u32::from_be_bytes(*rest.first_chunk()?) as usize;
        let one = rest.get(4..length)?;
        rest = &rest[length..];
        one.split_at_checked(4)
    })
}

/// The size an image is drawn at, and a blur of it.
fn picture(path: &Path) -> Option<(u32, u32, Option<String>)> {
    let bytes = fs::read(path).ok()?;
    let Some((decoder, turn)) = opened(&bytes) else {
        return written(&bytes).map(|(width, height)| (width, height, None));
    };
    let (width, height) = decoder.dimensions();
    let blur = DynamicImage::from_decoder(decoder).ok().and_then(|image| {
        let (mut blur, mut png) = (image.thumbnail(BLUR, BLUR), Cursor::new(vec![]));
        blur.apply_orientation(turn);
        DynamicImage::from(blur.to_rgba8()).write_to(&mut png, ImageFormat::Png).ok()?;
        Some(format!("data:image/png;base64,{}", BASE64_STANDARD.encode(png.into_inner())))
    });
    use Orientation::{Rotate90, Rotate90FlipH, Rotate270, Rotate270FlipH};
    let lies = matches!(turn, Rotate90 | Rotate270 | Rotate90FlipH | Rotate270FlipH);
    Some(if lies { (height, width, blur) } else { (width, height, blur) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_we_do_not_draw_says_its_size() {
        let boxed = |name: &[u8], inside: &[u8]| [&(inside.len() as u32 + 8).to_be_bytes()[..], name, inside].concat();
        let sized = boxed(b"ispe", &[0, 0, 0, 0, 0, 0, 0, 96, 0, 0, 0, 54]);
        let picture = |all: &[&[u8]]| {
            let all = boxed(b"iprp", &boxed(b"ipco", &all.concat()));
            let meta = boxed(b"meta", &[&[0; 4][..], &*boxed(b"hdlr", b"pict"), &all].concat());
            [boxed(b"ftyp", b"avif\0\0\0\0"), meta, b"\0\0\x09\0mdat".to_vec()].concat()
        };
        assert_eq!(written(&picture(&[&boxed(b"pixi", b"\0"), &sized])), Some((96, 54)));
        assert_eq!(written(&picture(&[&sized, &boxed(b"irot", &[1])])), Some((54, 96)));
        assert_eq!(written(&picture(&[&sized, &boxed(b"irot", &[2])])), Some((96, 54)));
        assert_eq!(written(&picture(&[&sized, &sized])), None, "tiles");
        assert_eq!(measure(&BASE64_STANDARD.encode(picture(&[&sized]))), Some((96, 54)));
        for cut in 0..60 {
            written(&picture(&[&sized])[..cut]);
        }
    }

    #[test]
    fn a_photo_is_measured_the_way_it_is_drawn() {
        let mut jpeg = Cursor::new(vec![]);
        DynamicImage::new_rgb8(40, 20).write_to(&mut jpeg, ImageFormat::Jpeg).unwrap();
        // The one field cameras write: which side is up.
        let exif = |side: u8| {
            let mut exif = b"\xff\xe1\0\x22Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0".to_vec();
            exif.extend([side, 0, 0, 0, 0, 0, 0]);
            exif
        };
        for (side, wanted) in [(1, (40, 20)), (3, (40, 20)), (6, (20, 40)), (8, (20, 40))] {
            let photo = [&jpeg.get_ref()[..2], &exif(side), &jpeg.get_ref()[2..]].concat();
            let path = std::env::temp_dir().join(format!("boite-photo-{}-{side}", std::process::id()));
            fs::write(&path, photo).unwrap();
            let (width, height, blur) = picture(&path).unwrap();
            fs::remove_file(&path).unwrap();
            assert_eq!((width, height), wanted, "side {side}");
            assert!(blur.unwrap().len() < 300);
        }
    }
}
