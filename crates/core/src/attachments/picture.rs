//! What a page shows of a picture before it has it: its size, and a blur of it.

use crate::error::Result;
use api::messages::Outline;
use base64::prelude::{BASE64_STANDARD, Engine};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, metadata::Orientation};
use std::{
    fs,
    io::{Cursor, Read},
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

/// An image that can be drawn, and which of its sides is up.
pub(super) fn opened(path: &Path) -> Option<(impl ImageDecoder, Orientation)> {
    let mut reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(128 << 20);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let turn = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    Some((decoder, turn))
}

/// The size of a picture that is given as text.
pub fn measure(data: &str) -> Option<(u32, u32)> {
    // The start of a file says it. Only a photo may have a long description of itself first.
    let start = |letters: usize| BASE64_STANDARD.decode(&data.as_bytes()[..data.len().min(letters)]).ok();
    let read = |bytes: Vec<u8>| {
        ImageReader::new(Cursor::new(&bytes)).with_guessed_format().ok()?.into_dimensions().ok().or_else(|| png(&bytes))
    };
    start(64 << 10).and_then(read).or_else(|| start(data.len()).and_then(read))
}

/// What the first field of a PNG says of its size, whatever is wrong with the rest.
fn png(bytes: &[u8]) -> Option<(u32, u32)> {
    let sizes = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")?;
    let number = |at: usize| Some(u32::from_be_bytes(sizes.get(at..at + 4)?.try_into().ok()?));
    Some((number(0)?, number(4)?)).filter(|(width, height)| *width > 0 && *height > 0)
}

/// The size an image is drawn at, and a blur of it.
fn picture(path: &Path) -> Option<(u32, u32, Option<String>)> {
    let Some((decoder, turn)) = opened(path) else {
        let mut start = vec![];
        fs::File::open(path).ok()?.take(24).read_to_end(&mut start).ok()?;
        return png(&start).map(|(width, height)| (width, height, None));
    };
    let (width, height) = decoder.dimensions();
    let blur = DynamicImage::from_decoder(decoder).ok().and_then(|image| {
        let (mut blur, mut png) = (image.thumbnail(BLUR, BLUR), Cursor::new(vec![]));
        blur.apply_orientation(turn);
        blur.to_rgba8().write_to(&mut png, ImageFormat::Png).ok()?;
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
