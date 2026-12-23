//! Files read back from the message that holds them, and the smaller copies of a picture that a conversation shows.
//! A copy stands beside its picture and leaves with it.

use super::{Stored, encoded, held, in_background, picture::opened};
use crate::{
    App, disk,
    error::{Error, Result},
    messages,
    router::Ctx,
    tickets::{self, Given},
};
use api::{
    ThreadId,
    artifacts::{CopyParams, SIZES},
    attachments::{Bytes, LARGEST, ReadParams},
    messages::{File, Image, Part},
    threads::Thread,
};
use image::{DynamicImage, ImageDecoder, ImageFormat, codecs::jpeg::JpegEncoder, imageops::FilterType};
use parking_lot::Mutex;
use std::{
    fs::{self, File as Opened},
    io::{Cursor, Read},
    path::{Path, PathBuf},
};

/// The sides of a copy for a client that names none: a screen, and a thumbnail.
const SCREEN: u32 = 1280;
const THUMB: u32 = 320;

pub async fn read(ctx: Ctx, ReadParams { part, copy, display, thumb }: ReadParams) -> Result<Bytes> {
    in_background(move || {
        let app = ctx.app;
        let thread = part.thread_id;
        let (file, part) = app.read(|view| {
            let (place, part) = messages::find(view, part)?;
            Ok((held(view, place)?, part))
        })?;
        let (Part::Image(Image { mime_type: mime, data, alt: name, .. })
        | Part::File(File { mime_type: mime, data, name, .. })) = part
        else {
            return Err(Error::NotFound("There is no file there.".into()));
        };
        let Some(file) = file else { return Ok(Bytes { data, ..Bytes::default() }) };
        let plain = if thumb == Some(true) { THUMB } else { SCREEN };
        let most = copy.preview_max.or((display == Some(true)).then_some(plain));
        let asked = CopyParams { preview_max: most, ..copy };
        let given = given(app, thread, &file, (mime, name.unwrap_or_default()), asked)?;
        let bytes = fs::metadata(&given.path).map_or(0, |found| found.len());
        let mut answer = Bytes { mime_type: Some(given.mime.clone()), bytes: Some(bytes), ..Bytes::default() };
        if copy.ticket == Some(true) {
            answer.url = Some(tickets::lasting(app, given));
        } else if bytes <= LARGEST {
            answer.data = encoded(&given.path)?;
        } else {
            return Err(Error::NotFound(format!(
                "This file is too large to open here. It is on the machine of the conversation: {}",
                given.path.display()
            )));
        }
        Ok(answer)
    })
    .await
}

/// The copy for an agent of a picture with a side longer than `most`, in its own format. One that moves or that we
/// cannot draw has none, and goes as it is.
pub(super) fn fitted(path: &Path, mime: &str, most: u32) -> Option<PathBuf> {
    let format = ImageFormat::from_mime_type(mime).filter(|format| *format != ImageFormat::Gif)?;
    let (decoder, turn) = opened(path)?;
    let (width, height) = decoder.dimensions();
    if width.max(height) <= most {
        return None;
    }
    let copy = path.with_file_name(format!("{most}.{}", format.extensions_str().first()?));
    let _one = MAKING.lock();
    if !copy.is_file() {
        let mut picture = DynamicImage::from_decoder(decoder).ok()?.resize(most, most, FilterType::Triangle);
        picture.apply_orientation(turn);
        let mut bytes = Cursor::new(vec![]);
        picture.write_to(&mut bytes, format).ok()?;
        disk::write_whole(&copy, bytes.into_inner()).ok()?;
    }
    Some(copy)
}

/// One at a time: the screenshots of a page together would take all of the machine.
static MAKING: Mutex<()> = Mutex::new(());

/// A picture lighter than this needs no copy to be shown at its own size.
const LIGHT: u64 = 256 << 10;

/// A file of a conversation, or the copy of a picture whose longest side fits. One that already does and is light, that
/// moves or that we cannot draw is its own copy.
pub fn given(
    app: &'static App,
    thread: ThreadId,
    file: &Stored,
    (mime, name): (String, String),
    asked: CopyParams,
) -> Result<Given> {
    let Thread { incognito, incognito_parent, .. } = app.read(|view| view.get(thread))?;
    let whole = Given { path: file.path(app), mime, name, is_kept: !(incognito || incognito_parent) };
    let Some(most) = asked.preview_max else { return Ok(whole) };
    if !SIZES.contains(&most) {
        return Err(Error::Invalid(format!(
            "previewMax: expected one of {}",
            SIZES.map(|size| size.to_string()).join(", ")
        )));
    }
    let side = file.outline.width.max(file.outline.height);
    let fits = side.is_none_or(|side| side <= most);
    if fits && file.bytes() <= LIGHT || side.is_none() || moves(&whole.path)? {
        return Ok(whole);
    }
    let _one = MAKING.lock();
    let kinds = [("jpg", "image/jpeg"), ("webp", "image/webp")];
    let copy = |(kind, mime): (&str, &str)| Given {
        path: whole.path.with_file_name(format!("{most}.{kind}")),
        mime: mime.into(),
        name: whole.name.clone(),
        is_kept: whole.is_kept,
    };
    if let Some(made) = kinds.map(copy).into_iter().find(|copy| copy.path.is_file()) {
        return Ok(made);
    }
    let Some((decoder, turn)) = opened(&whole.path) else { return Ok(whole) };
    let Ok(picture) = DynamicImage::from_decoder(decoder) else { return Ok(whole) };
    let mut picture = if fits { picture } else { picture.resize(most, most, FilterType::Triangle) };
    picture.apply_orientation(turn);
    let (picture, mut bytes) = (picture.to_rgba8(), Cursor::new(vec![]));
    // A JPEG is several times smaller, and has no holes.
    let made = if picture.pixels().all(|pixel| pixel.0[3] == 255) {
        let picture = DynamicImage::from(picture).into_rgb8();
        picture.write_with_encoder(JpegEncoder::new_with_quality(&mut bytes, 80))?;
        copy(kinds[0])
    } else {
        picture.write_to(&mut bytes, ImageFormat::WebP)?;
        copy(kinds[1])
    };
    disk::write_whole(&made.path, bytes.into_inner())?;
    Ok(made)
}

/// Whether a picture may have more than one frame, of which a copy would show the first.
fn moves(path: &Path) -> Result<bool> {
    let mut start = vec![];
    Opened::open(path)?.take(21).read_to_end(&mut start)?;
    let is_film = |flags: &u8| start[8..].starts_with(b"WEBPVP8X") && flags & 2 != 0;
    Ok(start.starts_with(b"GIF8") || start.get(20).is_some_and(is_film))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_longer_than_an_agent_takes_is_made_smaller_in_its_own_format() {
        let folder = std::env::temp_dir().join(format!("boite-fitted-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        for (mime, extension) in [("image/png", "png"), ("image/jpeg", "jpg"), ("image/webp", "webp")] {
            let path = folder.join(format!("wide.{extension}"));
            DynamicImage::new_rgb8(400, 100).save(&path).unwrap();
            assert_eq!(fitted(&path, mime, 400), None, "it fits");
            let copy = fitted(&path, mime, 200).unwrap();
            assert_eq!(image::image_dimensions(&copy).unwrap(), (200, 50), "{mime}");
            assert_eq!(ImageFormat::from_path(&copy).unwrap(), ImageFormat::from_mime_type(mime).unwrap());
            assert_eq!(fitted(&path, mime, 200), Some(copy), "made once");
        }
        let (moves, broken) = (folder.join("wide.gif"), folder.join("broken.png"));
        DynamicImage::new_rgba8(400, 100).save(&moves).unwrap();
        fs::write(&broken, "no picture").unwrap();
        assert_eq!((fitted(&moves, "image/gif", 200), fitted(&broken, "image/png", 200)), (None, None));
        fs::remove_dir_all(&folder).unwrap();
    }
}
