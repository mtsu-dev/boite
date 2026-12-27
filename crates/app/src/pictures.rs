//! The pictures of a conversation: asked of the core once they are in view, at the size they show, decoded away from the
//! frame, and let go once nothing has drawn them for a while.

mod printed;
mod view;
mod viewer;

pub use viewer::{Seen, Viewer};

use crate::{link::Link, shown, store::Conversation, store::News, theme::Theme};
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
use std::{collections::HashMap, io, path::Path};

/// So many frames after it was last drawn, a picture goes.
const KEPT: u64 = 120;
/// The longest side of the small one that comes with what an agent looked at.
const SMALL: u32 = 320;
/// The longest side of one that is here as it was made.
const LARGE: u32 = 4096;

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
    There(TextureHandle, Vec2),
    /// There is none to show.
    None,
}

/// Those asked for, and when they were last drawn.
type Known = HashMap<Picture, (u64, Held)>;

impl Picture {
    /// The same one at the size that fills so many points.
    pub fn at(self, points: f32, scale: f32) -> Self {
        let side = SIZES.into_iter().find(|side| *side as f32 >= points * scale);
        Self { side: side.unwrap_or(SIZES[SIZES.len() - 1]), ..self }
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
        let Some(Held::There(texture, _)) = held else {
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
        self.ask(link, open, move |data| {
            News::Picture(self, data.ok().and_then(|data| read(&bytes(&data)?, self.side)))
        });
    }

    /// Asks for all of it, for the clipboard or for the downloads.
    pub fn take(self, link: &Link, open: &Conversation, name: String, saves: bool) {
        self.whole().ask(link, open, move |data| {
            let taken = data.map_err(|problem| problem.message).and_then(|data| {
                let bytes = bytes(&data).ok_or(io::ErrorKind::InvalidData.to_string())?;
                if saves {
                    return shown::put(&named(&name, &bytes), &bytes).map(|_| None).map_err(|error| error.to_string());
                }
                read(&bytes, LARGE).map(Some).ok_or(io::ErrorKind::InvalidData.to_string())
            });
            News::Taken(taken)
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
        let side = (self.side < LARGE).then_some(self.side);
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
    pub fn keep(self, ctx: &egui::Context, image: Option<ColorImage>) {
        let held = image.map_or(Held::None, |image| {
            let made = image.source_size();
            Held::There(ctx.load_texture("picture", image, TextureOptions::LINEAR), made)
        });
        ctx.data_mut(|data| {
            let known = data.get_temp_mut_or_default::<Known>(Id::NULL).get_mut(&self);
            known.into_iter().for_each(|(_, before)| *before = held.clone());
        });
    }
}

/// Has those that did not come asked for again, once something draws them.
pub fn again(ctx: &egui::Context) {
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<Known>(Id::NULL).retain(|_, (_, held)| !matches!(held, Held::None));
    });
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
    let endings = image::guess_format(bytes).map_or(&[][..], |format| format.extensions_str());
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

/// Lets go of what is no longer on screen.
pub fn sweep(ctx: &egui::Context) {
    let now = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Known>(Id::NULL).retain(|_, (seen, _)| *seen + KEPT > now));
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(picture_name(Some("A map"), "image/jpeg"), "A map.jpg");
        let saved = file_name(&long, &["jpg", "jpeg"]);
        assert!(saved.len() <= 128 && saved.starts_with("A map of the bikes. A") && saved.ends_with(".jpg"), "{saved}");
        assert_eq!(file_name("bikes.jpeg", &["jpg", "jpeg"]), "bikes.jpeg");
    }
}
