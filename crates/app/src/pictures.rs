//! The pictures of a conversation: asked of the core once they are in view, at the size they show, decoded away from the
//! frame, and let go once nothing has drawn them for a while.

pub mod kept;
mod printed;
pub mod shapes;
mod view;
mod viewer;

pub use viewer::{Seen, To, Viewer};

use crate::{link::Link, outside, shown, store::Conversation, store::News, tasks, theme::Theme};
use api::{
    MessageId, Problem,
    artifacts::{self, CopyParams, SIZES},
    attachments,
    messages::{Document, Part, PartParams, ToolParams, ToolPart},
    windows::Taken,
};
use base64::{Engine, prelude::BASE64_STANDARD};
use egui::{
    Color32, ColorImage, CornerRadius, Id, Rect, TextureHandle, TextureOptions, Ui, Vec2, epaint::RectShape, pos2, vec2,
};
use image::imageops::FilterType;
use shapes::{Shapes, Size};
use std::{collections::HashMap, io, path::Path};

/// So many frames after it was last drawn, a picture goes.
const KEPT: u64 = 120;
/// The longest side of the small one that comes with what an agent looked at.
const SMALL: u32 = 320;
/// The longest side of one that is here as it was made.
const LARGE: u32 = 4096;
/// The same for shapes: what is seen of them nearer than that is drawn again.
pub const DRAWN: u32 = 2048;
/// Shapes are drawn for each of so many pixels more, and not for each one while a window grows.
const STEP: u32 = 64;

/// Which picture, and the longest side it is wanted at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Picture {
    pub message: MessageId,
    pub part: usize,
    /// Which document of a call, for one that a tool gave.
    pub document: Option<usize>,
    pub side: u32,
}

/// Where one that was asked for stands.
#[derive(Clone)]
enum Held {
    Asked,
    /// With the size it was made in, which can be larger than what is kept of it.
    /// Shapes come with themselves.
    There(TextureHandle, Vec2, Option<Shapes>),
    /// There is none to show.
    None,
}

/// What was read of one that came.
#[derive(Default)]
pub struct Came {
    pub image: Option<ColorImage>,
    /// It is written as shapes, which were given up when there is no image.
    pub shapes: Option<Shapes>,
}

/// Those asked for, and when they were last drawn.
type Known = HashMap<Picture, (u64, Held)>;
/// How large those of shapes were made, which stays once they go.
type Made = HashMap<shown::Which, Vec2>;

impl Picture {
    /// The same one at the size that fills so many points.
    pub fn at(self, points: f32, scale: f32) -> Self {
        let side = SIZES.into_iter().find(|side| *side as f32 >= points * scale);
        Self { side: side.unwrap_or(SIZES[SIZES.len() - 1]), ..self }
    }

    /// The same for one of shapes, which has no copies and is drawn for its place.
    pub fn drawn(self, points: f32, scale: f32) -> Self {
        Self { side: ((points * scale) as u32 + 1).next_multiple_of(STEP).min(DRAWN), ..self }
    }

    /// The same one as it was made.
    const fn whole(self) -> Self {
        Self { side: LARGE, ..self }
    }

    /// Where it stands, now that something draws it: nothing when it has yet to be asked for.
    fn held(self, ctx: &egui::Context) -> Option<Held> {
        let now = ctx.cumulative_pass_nr();
        ctx.data_mut(|data| {
            let (seen, held) = data.get_temp_mut_or_default::<Known>(Id::NULL).get_mut(&self)?;
            *seen = now;
            Some(held.clone())
        })
    }

    /// Draws it whole in a place, or over all of it. Returns whether it has yet to be asked for.
    pub fn paint(self, ui: &Ui, place: Rect, corners: impl Into<CornerRadius>, fills: bool) -> bool {
        if !ui.is_rect_visible(place) {
            return false;
        }
        let (held, corners) = (self.held(ui.ctx()), corners.into());
        let Some(Held::There(texture, ..)) = held else {
            ui.painter().rect_filled(place, corners, Theme::of(ui.ctx()).card);
            return held.is_none();
        };
        let by = place.size() / texture.resolution_vec2();
        let size = texture.resolution_vec2() * if fills { by.max_elem() } else { by.min_elem() };
        let shown = (place.size() / size).min(vec2(1.0, 1.0));
        // One that is cut shows its top, and the middle of its width.
        let part = Rect::from_min_size(pos2((1.0 - shown.x) / 2.0, 0.0), shown);
        let place = Rect::from_center_size(place.center(), size.min(place.size()));
        ui.painter().add(RectShape::filled(place, corners, Color32::WHITE).with_texture(texture.id(), part));
        false
    }

    /// Asks the core for it, unless that is done.
    pub fn fetch(self, ctx: &egui::Context, link: &Link, open: &Conversation) {
        let asked = (ctx.cumulative_pass_nr(), Held::Asked);
        let before = ctx.data_mut(|data| {
            let known = data.get_temp_mut_or_default::<Known>(Id::NULL);
            known.contains_key(&self) || known.insert(self, asked).is_some()
        });
        if before {
            return;
        }
        let news = link.newsman();
        self.ask(link, open, move |data| {
            apart(news, data.ok().and_then(|data| bytes(&data)), move |bytes| {
                News::Picture(self, came(bytes, self.side))
            })
        });
    }

    /// Asks for all of it.
    pub fn take(self, link: &Link, open: &Conversation, name: String, to: To) {
        let news = link.newsman();
        self.whole().ask(link, open, move |data| {
            let problem = data.as_ref().err().map(|problem| problem.message.clone());
            apart(news, data.ok().and_then(|data| bytes(&data)), move |bytes| {
                News::Taken(taken(bytes, problem, &name, to))
            })
        });
    }

    /// Asks the core for its bytes, in base64.
    fn ask(
        self,
        link: &Link,
        open: &Conversation,
        then: impl FnOnce(Result<String, Problem>) -> News + Send + 'static,
    ) {
        let (thread_id, message_id, part_index) = (open.thread, self.message, self.part);
        let side = SIZES.contains(&self.side).then_some(self.side);
        let copy = CopyParams { preview_max: side, ticket: Some(false) };
        let part = open.part(message_id, part_index);
        let artifact = match part {
            Some(Part::Artifact(artifact)) => Some(&artifact.id),
            // What was looked at has a small one with it.
            Some(Part::WindowCapture(taken)) if self.side > SMALL => taken.artifact_id.as_ref(),
            _ => None,
        };
        if let Some(artifact_id) = artifact.cloned() {
            let asked = artifacts::ReadParams { thread_id, message_id, artifact_id, view: false, renew: None, copy };
            return link.try_ask::<artifacts::Read>(asked, move |answer| then(answer.map(|file| file.url)));
        }
        match part {
            Some(Part::Image(_) | Part::File(_)) => {
                let part = PartParams { thread_id, message_id, part_index };
                let asked = attachments::ReadParams { copy, ..part.into() };
                link.try_ask::<attachments::Read>(asked, move |answer| then(answer.map(|bytes| bytes.data)));
            }
            Some(Part::WindowCapture(Taken { thumbnail: Some(small), .. })) => {
                let data = small.data.clone();
                link.aside(move || then(Ok(data)));
            }
            Some(Part::Tool(call)) => {
                let asked = ToolParams { thread_id, message_id, tool_id: call.tool_id.clone(), diffs_only: false };
                link.try_ask::<ToolPart>(asked, move |answer| {
                    let documents = match answer.map(|answer| answer.part.read()) {
                        Ok(Ok(Part::Tool(call))) => call.documents,
                        _ => Vec::new(),
                    };
                    let document = documents.into_iter().nth(self.document.unwrap_or_default());
                    then(Ok(if let Some(Document::Image { data, .. }) = document { data } else { String::new() }))
                });
            }
            _ => link.aside(move || then(Ok(String::new()))),
        }
    }

    /// Keeps one that came, unless nothing shows it any more.
    pub fn keep(self, ctx: &egui::Context, came: Came) {
        let held = came.image.map_or(Held::None, |image| {
            let made = image.source_size();
            if came.shapes.is_some() && self.document.is_none() {
                let which = (self.message, self.part);
                ctx.data_mut(|data| data.get_temp_mut_or_default::<Made>(Id::NULL).insert(which, made));
            }
            Held::There(ctx.load_texture("picture", image, TextureOptions::LINEAR), made, came.shapes)
        });
        ctx.data_mut(|data| {
            let known = data.get_temp_mut_or_default::<Known>(Id::NULL).get_mut(&self);
            known.into_iter().for_each(|(_, before)| *before = held.clone());
        });
    }
}

/// What becomes of one that is taken: it is in the downloads, or it goes to the clipboard.
fn taken(bytes: Option<Vec<u8>>, problem: Option<String>, name: &str, to: To) -> Result<Option<ColorImage>, String> {
    let invalid = || io::ErrorKind::InvalidData.to_string();
    let bytes = bytes.ok_or_else(|| problem.unwrap_or_else(invalid))?;
    if to != To::Clipboard {
        return put(name, &bytes, to).map(|()| None);
    }
    let image = if shapes::is(&bytes) { shapes::draw(&bytes.into(), Size::Own) } else { read(&bytes, LARGE) };
    image.map(Some).ok_or_else(invalid)
}

/// Puts it among the downloads, and has the system give it from there.
fn put(name: &str, bytes: &[u8], to: To) -> Result<(), String> {
    let path = shown::put(&named(name, bytes), bytes).map_err(|error| error.to_string())?;
    if to == To::Others {
        outside::sends(&path);
    }
    Ok(())
}

/// Does this with what came, on the thread that talks to the core. Shapes take longer: they have a thread of their own,
/// which gives its news itself.
fn apart(
    news: impl Fn(News) + Send + 'static,
    bytes: Option<Vec<u8>>,
    then: impl FnOnce(Option<Vec<u8>>) -> News + Send + 'static,
) -> News {
    if !bytes.as_deref().is_some_and(shapes::is) {
        return then(bytes);
    }
    tasks::aside(move || news(then(bytes)));
    News::Inside
}

/// Reads one that came, no larger than this.
fn came(bytes: Option<Vec<u8>>, side: u32) -> Came {
    let Some(bytes) = bytes else { return Came::default() };
    if !shapes::is(&bytes) {
        return Came { image: read(&bytes, side), shapes: None };
    }
    let shapes: Shapes = bytes.into();
    Came { image: shapes::draw(&shapes, Size::Side(side.min(DRAWN))), shapes: Some(shapes) }
}

/// The same for a small one that has a place of its own in the window, as a logo.
pub fn little(
    link: &Link,
    side: u32,
    then: impl FnOnce(Option<ColorImage>) -> News + Send + 'static,
) -> impl FnOnce(Option<String>) -> News + Send + 'static {
    let news = link.newsman();
    move |data| apart(news, data.and_then(|data| bytes(&data)), move |bytes| then(came(bytes, side).image))
}

/// Has those that did not come asked for again, once something draws them.
pub fn again(ctx: &egui::Context) {
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<Known>(Id::NULL).retain(|_, (_, held)| !matches!(held, Held::None));
    });
    kept::again(ctx);
    ctx.request_repaint();
}

/// Decodes what came, no larger than this: it runs on the thread that talks to the core.
pub fn decode(data: &str, side: u32) -> Option<ColorImage> {
    read(&bytes(data)?, side)
}

/// The bytes of what came: an address has them after a comma.
fn bytes(data: &str) -> Option<Vec<u8>> {
    BASE64_STANDARD.decode(data.rsplit(',').next()?).ok()
}

/// A name for a file of these bytes. That of a picture is mostly a sentence on it: a slash or a dot there is a sign like
/// another, and the ending is that of its kind.
fn named(name: &str, bytes: &[u8]) -> String {
    let shapes: &[&str] = if shapes::is(bytes) { &["svg"] } else { &[] };
    let endings = image::guess_format(bytes).map_or(shapes, |format| format.extensions_str());
    file_name(name, endings)
}

/// The same, for what has yet to come: its kind is told.
pub fn picture_name(name: Option<&str>, kind: &str) -> String {
    let told = kind.rsplit('/').next().and_then(|kind| kind.split('+').next()).unwrap_or_default();
    let told = [told];
    let endings = image::ImageFormat::from_mime_type(kind).map_or(&[][..], |format| format.extensions_str());
    file_name(name.unwrap_or_default(), if endings.is_empty() { &told } else { endings })
}

/// The same, for a kind whose files end in one of these.
fn file_name(name: &str, endings: &[&str]) -> String {
    let name = name.replace(['/', '\\'], "_");
    let has =
        Path::new(&name).extension().is_some_and(|end| endings.iter().any(|known| end.eq_ignore_ascii_case(known)));
    let name = if name.trim_matches(['.', ' ']).is_empty() { "image" } else { name.trim_end_matches(['.', ' ']) };
    match endings.first() {
        Some(ending) if !has => shown::cut(&format!("{}.{ending}", &name[..name.floor_char_boundary(120)]), 128),
        _ => shown::cut(name, 128),
    }
}

/// The same for the bytes of a file.
pub fn read(bytes: &[u8], side: u32) -> Option<ColorImage> {
    let image = image::load_from_memory(bytes).ok()?;
    let made = vec2(image.width() as f32, image.height() as f32);
    let large = image.width().max(image.height()) > side;
    let image = if large { image.resize(side, side, FilterType::Triangle) } else { image }.into_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, image.as_raw()).with_source_size(made))
}

/// Puts a picture in the place of the one before, as those that move do many times a second. One of the same size goes in
/// the same memory of the graphics card, where another would be asked for each time.
pub fn over(shown: &mut TextureHandle, picture: ColorImage) {
    if shown.resolution() == picture.resolution() {
        shown.set_partial([0, 0], picture, TextureOptions::LINEAR);
    } else {
        shown.set(picture, TextureOptions::LINEAR);
    }
}

/// How large each of shapes is that was drawn. Nothing says so of one that is out of view: a conversation that comes back
/// lays it out with this.
pub fn sizes(ctx: &egui::Context) -> HashMap<shown::Which, Option<Vec2>> {
    let size = |(which, made): (&shown::Which, &Vec2)| (*which, Some(*made));
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Made>(Id::NULL).iter().map(size).collect())
}

/// Lets go of what is no longer on screen.
pub fn sweep(ctx: &egui::Context) {
    let now = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Known>(Id::NULL).retain(|_, (seen, _)| *seen + KEPT > now));
    kept::sweep(ctx);
    shown::film::sweep(ctx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_that_moves_keeps_its_memory() {
        let ctx = egui::Context::default();
        let picture = |side| ColorImage::filled([side, 4], Color32::WHITE);
        let mut shown = ctx.load_texture("moves", picture(4), TextureOptions::LINEAR);
        let mut whole = |side| {
            over(&mut shown, picture(side));
            let mut delta = ctx.tex_manager().write().take_delta();
            let last = delta.set.drain().flat_map(|(id, all)| all.into_iter().map(move |one| (id, one)));
            let last = last.filter(|(id, _)| *id == shown.id()).last().unwrap().1.pos.is_none();
            delta.clear();
            last
        };
        assert_eq!([whole(4), whole(4), whole(5), whole(5)], [false, false, true, false]);
    }

    #[test]
    fn a_picture_is_saved_as_what_it_is() {
        let long = "A map of the bikes. ".repeat(20);
        for (name, saved) in [
            ("bikes.png", "bikes.png"),
            ("The stations and/or the bikes", "The stations and_or the bikes.png"),
            ("Eleven bikes, v1.2", "Eleven bikes, v1.2.png"),
            ("Eleven bikes.", "Eleven bikes.png"),
            ("bikes.PNG", "bikes.PNG"),
            ("", "image.png"),
        ] {
            assert_eq!(file_name(name, &["png"]), saved);
        }
        assert_eq!(picture_name(None, "image/svg+xml"), "image.svg");
        assert_eq!(named("A map", b"<?xml version='1.0'?><svg/>"), "A map.svg");
        assert_eq!(picture_name(Some("A map"), "image/jpeg"), "A map.jpg");
        let saved = file_name(&long, &["jpg", "jpeg"]);
        assert!(saved.len() <= 128 && saved.starts_with("A map of the bikes. A") && saved.ends_with(".jpg"), "{saved}");
        assert_eq!(file_name("bikes.jpeg", &["jpg", "jpeg"]), "bikes.jpeg");
    }
}
