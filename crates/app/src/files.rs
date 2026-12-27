//! Files that go with a prompt: read or pasted, shown in the box, and given to the core before the prompt that names them.

use crate::{
    app::{Order, View},
    cut, menu,
    shown::{Player, Want, Which, sound},
    texts::TAKE_OUT,
    theme::{Face, RADIUS_MD, TEXT_META, Theme, icon},
    voice,
    words::Words,
};
use anyhow::{Context as _, Result};
use api::{
    MessageId,
    attachments::{IMAGES, LARGEST, MOST},
    composer::Named,
    messages::{Attachment, Kind},
};
use base64::{Engine, prelude::BASE64_STANDARD};
use egui::{ColorImage, Id, Rect, Sense, StrokeKind, TextureHandle, Ui, pos2, vec2};
use image::{ImageFormat, RgbaImage, imageops::FilterType};
use std::{
    fs,
    io::Cursor,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};

/// The side of a picture in the box, and how much it is drawn from, for screens with small points.
const SIDE: f32 = 42.0;
const POINTS: u32 = 126;
const GAP: f32 = 6.0;
const NAME: f32 = 180.0;
/// The width of a sound.
const HEARD: f32 = 240.0;

/// A file in a box.
pub struct File {
    /// What this window calls it until the core named it.
    pub number: u64,
    name: Option<String>,
    named: Option<Named>,
    picture: Option<TextureHandle>,
    /// The sound of one that was just said.
    note: Option<Note>,
}

/// A recording that can be heard before it is sent. It is over when this goes.
struct Note {
    of: Which,
    data: String,
    player: Option<Player>,
}

impl Note {
    fn hear(&mut self, ctx: &egui::Context, want: Want) {
        let goes = self.player.as_ref().is_some_and(|player| match want {
            Want::From(second) => player.to(second),
            _ => player.turn(),
        });
        if !goes && let Ok(bytes) = BASE64_STANDARD.decode(&self.data) {
            self.player = Some(Player::new(ctx, self.of, bytes, want.second()));
        }
    }
}

/// What a person gave.
#[derive(Clone, Debug)]
pub enum Given {
    Path(PathBuf),
    Picture(std::sync::Arc<ColorImage>),
    /// One that went with a prompt they took back.
    Sent(Box<Attachment>),
}

/// A file that was read.
pub struct Read {
    pub file: Attachment,
    /// All of it, when it is too large to go at once.
    pub bytes: Option<Vec<u8>>,
    small: Option<ColorImage>,
}

impl Given {
    pub fn name(&self) -> String {
        match self {
            Self::Path(path) => path.file_name().unwrap_or_default().to_string_lossy().into(),
            Self::Picture(_) => "image.png".into(),
            Self::Sent(file) => file.name.clone().unwrap_or_else(|| file.mime_type.clone()),
        }
    }

    /// Reads it, away from the window: a large one takes a while.
    pub fn read(self) -> Result<Read> {
        let name = self.name();
        let bytes = match self {
            Self::Path(path) => fs::read(&path).with_context(|| format!("{name} could not be read"))?,
            Self::Picture(picture) => {
                let [width, height] = picture.resolution().map(|side| side as u32);
                let points = picture.pixels().iter().flat_map(egui::Color32::to_srgba_unmultiplied).collect();
                let mut png = Cursor::new(Vec::new());
                RgbaImage::from_raw(width, height, points)
                    .context("the picture is not whole")?
                    .write_to(&mut png, ImageFormat::Png)?;
                png.into_inner()
            }
            Self::Sent(file) => {
                let small = BASE64_STANDARD.decode(&file.data).ok().and_then(|bytes| small(&bytes));
                return Ok(Read { small, ..Read::sent(*file) });
            }
        };
        let format = image::guess_format(&bytes).ok().map(|format| format.to_mime_type());
        let picture = format.filter(|format| IMAGES.contains(format));
        let mime_type = picture.unwrap_or(if std::str::from_utf8(&bytes).is_ok() {
            "text/plain"
        } else {
            "application/octet-stream"
        });
        let kind = if picture.is_some() { Kind::Image } else { Kind::File };
        let whole = bytes.len() as u64 <= LARGEST;
        let data = if whole { BASE64_STANDARD.encode(&bytes) } else { String::new() };
        let small = picture.and_then(|_| small(&bytes));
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

/// A square of a picture, from its middle.
fn small(bytes: &[u8]) -> Option<ColorImage> {
    let small = image::load_from_memory(bytes).ok()?.resize_to_fill(POINTS, POINTS, FilterType::Triangle).to_rgba8();
    Some(ColorImage::from_rgba_unmultiplied([POINTS as usize; 2], &small))
}

impl File {
    /// One that is being read.
    pub fn coming(name: String) -> Self {
        static LAST: AtomicU64 = AtomicU64::new(0);
        Self { number: LAST.fetch_add(1, Relaxed), name: Some(name), named: None, picture: None, note: None }
    }

    /// One the core has already.
    pub fn known(named: Named) -> Self {
        Self { named: Some(named.clone()), ..Self::coming(named.name.unwrap_or_default()) }
    }

    /// What a person just said, with its sound.
    pub fn note(named: Named, data: String) -> Self {
        Self { note: Some(Note { of: (MessageId::new(), 0), data, player: None }), ..Self::known(named) }
    }

    pub fn show(&mut self, ctx: &egui::Context, read: &mut Read) {
        if let Some(small) = read.small.take() {
            let name = format!("file {}", self.number);
            self.picture = Some(ctx.load_texture(name, small, egui::TextureOptions::LINEAR));
        }
    }

    pub fn keep(&mut self, named: Named) {
        self.named = Some(named);
    }

    /// What a prompt calls it, once the core has it.
    pub fn named(&self) -> Option<Named> {
        self.named.clone()
    }

    /// What it is called for a person.
    fn said(&self, words: &Words) -> String {
        let name = self.name.as_deref().unwrap_or_default();
        let note = voice::length(name).map(|lasts| lasts.round().max(1.0) as u64);
        note.map_or_else(|| name.into(), |lasts| format!("{} {}:{:02}", words.say(voice::NOTE), lasts / 60, lasts % 60))
    }

    fn width(&self, view: &View) -> f32 {
        if self.note.is_some() {
            HEARD
        } else if self.picture.is_some() {
            SIDE
        } else {
            self.line(view).size().x.min(NAME) + 58.0
        }
    }

    fn line(&self, view: &View) -> std::sync::Arc<egui::Galley> {
        let theme = view.set.theme;
        let ink = if self.named.is_some() { theme.foreground } else { theme.suggestion };
        let name = self.said(view.set.words);
        view.set.line(name, Theme::text(Face::Text, TEXT_META, ink), f32::INFINITY)
    }
}

/// The room the files of a box take above its text.
pub fn height(view: &View, files: &[File], width: f32) -> f32 {
    places(view, files, width).last().map_or(0.0, |last| last.bottom() + 10.0)
}

/// Where each file goes, from the corner of the box on.
fn places(view: &View, files: &[File], width: f32) -> Vec<Rect> {
    let mut at = pos2(0.0, 0.0);
    let place = |file: &File| {
        let wide = file.width(view);
        if at.x > 0.0 && at.x + wide > width {
            at = pos2(0.0, at.y + SIDE + GAP);
        }
        let place = Rect::from_min_size(at, vec2(wide, SIDE));
        at.x += wide + GAP;
        place
    };
    files.iter().map(place).collect()
}

/// The files of a box, each with the way to take it out.
pub fn show(ui: &Ui, view: &View, files: &mut [File], area: Rect, orders: &mut Vec<Order>) {
    let (set, theme) = (view.set, view.set.theme);
    let places = places(view, files, area.width());
    for (file, place) in files.iter_mut().zip(places) {
        let place = place.translate(area.min.to_vec2());
        let name = file.said(set.words);
        match &file.picture {
            _ if file.note.is_some() => {
                ui.painter().rect_filled(place, RADIUS_MD, theme.card);
            }
            Some(picture) => {
                let ink = if file.named.is_some() { 1.0 } else { 0.5 };
                egui::Image::new(picture)
                    .corner_radius(RADIUS_MD)
                    .tint(egui::Color32::WHITE.gamma_multiply(ink))
                    .paint_at(ui, place);
            }
            None => {
                ui.painter().rect_filled(place, RADIUS_MD, theme.card);
                let mark = set.icon(icon::FILE_TEXT, 18.0, theme.muted);
                ui.painter().galley(pos2(place.left() + 10.0, place.center().y - 9.0), mark, theme.muted);
                let line = Rect::from_min_max(
                    pos2(place.left() + 36.0, place.top()),
                    pos2(place.right() - 20.0, place.bottom()),
                );
                cut::line(ui, file.line(view), line);
            }
        }
        ui.painter().rect_stroke(place, RADIUS_MD, Theme::hairline(theme.border), StrokeKind::Inside);
        ui.interact(place, Id::unique(("file", file.number)), Sense::hover()).on_hover_text(&name);
        if let (Some(note), Some(own)) = (&mut file.note, &file.name) {
            let mut wants = Vec::new();
            sound::show(ui, set, place.with_max_x(place.right() - 18.0), (note.of, own), &mut wants);
            for want in wants {
                if let Order::File(_, want) = want {
                    note.hear(ui.ctx(), want);
                }
            }
        }
        let corner = pos2(place.right() - 9.0, place.top() + 9.0);
        ui.painter().circle_filled(corner, 8.0, theme.surface_2);
        let out = format!("{} {name}", set.words.say(TAKE_OUT));
        if menu::small(ui, set, Id::unique(("out", file.number)), corner, icon::CLOSE, &out).clicked() {
            orders.push(Order::TakeOut(file.number));
        }
    }
}
