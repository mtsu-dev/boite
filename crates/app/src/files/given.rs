//! What a person gives to go with a prompt, and how it is read: away from the window, for a large one takes a while.

use super::light::{self, Made};
use crate::pictures::kept;
use anyhow::{Context as _, Result, bail};
use api::{
    attachments::{IMAGES, LARGEST, MOST},
    messages::{Attachment, Kind},
};
use base64::{Engine, prelude::BASE64_STANDARD};
use egui::{Color32, ColorImage};
use image::{DynamicImage, ImageFormat, RgbaImage};
use std::{
    fs,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::Arc,
};

/// What a person gave.
#[derive(Clone, Debug)]
pub enum Given {
    Path(PathBuf),
    /// A file that a browser gave, with its name.
    Bytes(String, Vec<u8>),
    /// One that it could not give, or that is too large for a page.
    Lost(String),
    Picture(Arc<ColorImage>),
    /// One that went with a prompt they took back.
    Sent(Box<Attachment>),
}

/// A file that was read.
pub struct Read {
    pub file: Attachment,
    /// All of it, when it is too large to go at once.
    pub bytes: Option<Vec<u8>>,
    pub(super) small: Option<ColorImage>,
}

impl Given {
    pub fn name(&self) -> String {
        match self {
            Self::Path(path) => path.file_name().unwrap_or_default().to_string_lossy().into(),
            Self::Bytes(name, _) | Self::Lost(name) => name.clone(),
            Self::Picture(_) => "image.png".into(),
            Self::Sent(file) => file.name.clone().unwrap_or_else(|| file.mime_type.clone()),
        }
    }

    /// Whether it looks like a picture before it is read.
    pub fn is_picture(&self) -> bool {
        match self {
            Self::Path(path) => is_picture(path),
            Self::Bytes(name, _) => is_picture(Path::new(name)),
            Self::Lost(_) => false,
            Self::Picture(_) => true,
            Self::Sent(file) => file.kind == Kind::Image,
        }
    }

    /// Reads it, away from the window: a large one takes a while.
    pub fn read(self) -> Result<Read> {
        let name = self.name();
        // What reads a picture may fail on one that is made wrong.
        let read = catch_unwind(AssertUnwindSafe(|| self.opened(name.clone())));
        read.unwrap_or_else(|_| bail!("{name} could not be read"))
    }

    fn opened(self, name: String) -> Result<Read> {
        let given = |bytes: Vec<u8>| {
            let made = light::alone(&bytes);
            (bytes, made)
        };
        let (bytes, made) = match self {
            Self::Path(path) => given(fs::read(&path).with_context(|| format!("{name} could not be read"))?),
            Self::Bytes(_, bytes) => given(bytes),
            Self::Lost(_) => bail!("{name} could not be read"),
            Self::Picture(picture) => {
                (Vec::new(), Some(drawn(&picture).and_then(light::copied).context("the picture is not whole")?))
            }
            Self::Sent(file) => {
                let small = BASE64_STANDARD.decode(&file.data).ok().and_then(|bytes| kept::small(&bytes));
                return Ok(Read { small, ..Read::sent(*file) });
            }
        };
        let (name, bytes) = match made {
            Some(Made { bytes, format }) => (light::renamed(&name, format), bytes),
            None => (name, bytes),
        };
        let format = image::guess_format(&bytes).ok().map(|format| format.to_mime_type());
        let picture = format.filter(|format| IMAGES.contains(format));
        let mime_type = picture.or_else(|| plays(&name)).unwrap_or(if std::str::from_utf8(&bytes).is_ok() {
            "text/plain"
        } else {
            "application/octet-stream"
        });
        let kind = if picture.is_some() { Kind::Image } else { Kind::File };
        let whole = bytes.len() as u64 <= LARGEST;
        let data = if whole { BASE64_STANDARD.encode(&bytes) } else { String::new() };
        let small = picture.and_then(|_| kept::small(&bytes));
        let file = Attachment { kind, mime_type: mime_type.into(), data, name: Some(name) };
        Ok(Read { file, bytes: (!whole).then_some(bytes), small })
    }
}

impl Read {
    /// One the core has all the pieces of.
    pub fn sent(file: Attachment) -> Self {
        Self { file, bytes: None, small: None }
    }
}

/// One that was copied, as what makes files of pictures takes it.
pub(super) fn drawn(picture: &ColorImage) -> Option<DynamicImage> {
    let [width, height] = picture.resolution().map(|side| side as u32);
    let points = picture.pixels().iter().flat_map(Color32::to_srgba_unmultiplied).collect();
    RgbaImage::from_raw(width, height, points).map(DynamicImage::from)
}

/// By its name.
fn is_picture(path: &Path) -> bool {
    ImageFormat::from_path(path).is_ok_and(|format| IMAGES.contains(&format.to_mime_type()))
}

/// What a film or a sound is, by its name: its message plays it.
fn plays(name: &str) -> Option<&'static str> {
    Some(match &*Path::new(name).extension()?.to_string_lossy().to_ascii_lowercase() {
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "ogg" | "opus" => "audio/ogg",
        "flac" => "audio/flac",
        _ => return None,
    })
}

/// The files of a folder, and of those in it. The core takes no more than so many with one prompt.
pub fn inside(folder: PathBuf) -> Vec<PathBuf> {
    let (mut folders, mut files) = (vec![folder], Vec::new());
    while let Some(folder) = folders.pop()
        && files.len() < MOST
    {
        let Ok(entries) = fs::read_dir(folder) else {
            continue;
        };
        for path in entries.flatten().map(|entry| entry.path()) {
            // What a system or a tool keeps there is not what the person means.
            if path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.')) {
                continue;
            }
            if path.is_dir() { folders.push(path) } else { files.push(path) }
        }
    }
    files.truncate(MOST);
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_film_that_is_sent_can_be_played() {
        let kind = |name: &str| Given::Bytes(name.into(), vec![0xff, 0]).read().unwrap().file.mime_type;
        let names = ["one.MP4", "two.mp3", "three.bin", "four"].map(kind);
        assert_eq!(names, ["video/mp4", "audio/mpeg", "application/octet-stream", "application/octet-stream"]);
    }
}
