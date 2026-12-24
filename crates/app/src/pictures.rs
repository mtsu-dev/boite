//! The pictures of a conversation: asked of the core once they are in view, at the size they show, decoded away from the
//! frame, and let go once nothing has drawn them for a while.

use crate::{link::Link, store::Conversation, store::News, theme::Theme};
use api::{
    MessageId, Problem,
    artifacts::{self, CopyParams, SIZES},
    attachments,
    messages::{Document, Part, PartParams, ToolParams, ToolPart},
    windows::Taken,
};
use base64::{Engine, prelude::BASE64_STANDARD};
use egui::{
    Color32, ColorImage, CornerRadius, Id, Modal, Rect, Sense, TextureHandle, TextureOptions, Ui, epaint::RectShape,
    pos2, vec2,
};
use image::imageops::FilterType;
use std::collections::HashMap;

/// So many frames after it was last drawn, a picture goes.
const KEPT: u64 = 120;
/// The longest side of the small one that comes with what an agent looked at.
const SMALL: u32 = 320;
/// Around one that is shown large.
const MARGIN: f32 = 48.0;

/// Which picture, and the longest side it is wanted at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Picture {
    pub message: MessageId,
    pub part: usize,
    /// Which document of a call, for one that a tool gave.
    pub document: Option<usize>,
    pub side: u32,
}

/// Those asked for: without a texture until it came, and for good when there is none to show.
type Known = HashMap<Picture, (u64, Option<TextureHandle>)>;

impl Picture {
    /// The same one at the size that fills so many points.
    pub fn at(self, points: f32, scale: f32) -> Self {
        let side = SIZES.into_iter().find(|side| *side as f32 >= points * scale);
        Self { side: side.unwrap_or(SIZES[SIZES.len() - 1]), ..self }
    }

    /// Draws it whole in a place, or over all of it. Returns whether it has yet to be asked for.
    pub fn paint(self, ui: &Ui, place: Rect, corners: impl Into<CornerRadius>, fills: bool) -> bool {
        if !ui.is_rect_visible(place) {
            return false;
        }
        let now = ui.ctx().cumulative_pass_nr();
        let known = ui.ctx().data_mut(|data| {
            let all = data.get_temp_mut_or_default::<Known>(Id::NULL);
            let before = all.get(&self).map(|(_, texture)| texture.clone());
            all.insert(self, (now, before.clone().flatten()));
            before
        });
        let (asks, corners) = (known.is_none(), corners.into());
        let Some(texture) = known.flatten() else {
            ui.painter().rect_filled(place, corners, Theme::of(ui.ctx()).card);
            return asks;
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

    /// Asks the core for its bytes.
    pub fn fetch(self, link: &Link, open: &Conversation) {
        let (thread_id, message_id, part_index) = (open.thread, self.message, self.part);
        let copy = CopyParams { preview_max: Some(self.side), ticket: Some(false) };
        let part = open.part(message_id, part_index);
        let artifact = match part {
            Some(Part::Artifact(artifact)) => Some(&artifact.id),
            // What was looked at has a small one with it.
            Some(Part::WindowCapture(taken)) if self.side > SMALL => taken.artifact_id.as_ref(),
            _ => None,
        };
        if let Some(artifact_id) = artifact.cloned() {
            let asked = artifacts::ReadParams { thread_id, message_id, artifact_id, view: false, renew: None, copy };
            return link.try_ask::<artifacts::Read>(asked, move |answer| self.came(answer.map(|file| file.url)));
        }
        match part {
            Some(Part::Image(_)) => {
                let part = PartParams { thread_id, message_id, part_index };
                let asked = attachments::ReadParams { copy, ..part.into() };
                link.try_ask::<attachments::Read>(asked, move |answer| self.came(answer.map(|bytes| bytes.data)));
            }
            Some(Part::WindowCapture(Taken { thumbnail: Some(small), .. })) => {
                let data = small.data.clone();
                link.aside(move || self.came(Ok(data)));
            }
            Some(Part::Tool(call)) => {
                let asked = ToolParams { thread_id, message_id, tool_id: call.tool_id.clone(), diffs_only: false };
                link.try_ask::<ToolPart>(asked, move |answer| {
                    let documents = match answer.map(|answer| answer.part.read()) {
                        Ok(Ok(Part::Tool(call))) => call.documents,
                        _ => Vec::new(),
                    };
                    let document = documents.into_iter().nth(self.document.unwrap_or_default());
                    self.came(Ok(if let Some(Document::Image { data, .. }) = document { data } else { String::new() }))
                });
            }
            _ => {}
        }
    }

    fn came(self, answer: Result<String, Problem>) -> News {
        News::Picture(self, answer.ok().and_then(|data| decode(&data, self.side)))
    }

    /// Keeps one that came, unless nothing shows it any more.
    pub fn keep(self, ctx: &egui::Context, image: ColorImage) {
        let texture = ctx.load_texture("picture", image, TextureOptions::LINEAR);
        ctx.data_mut(|data| {
            let known = data.get_temp_mut_or_default::<Known>(Id::NULL).get_mut(&self);
            known.into_iter().for_each(|(_, shown)| *shown = Some(texture.clone()));
        });
    }

    /// Shows it as large as the window lets it be, over everything. Returns whether it is still looked at, and whether it
    /// has yet to be asked for.
    pub fn look(self, ui: &Ui, name: &str) -> (bool, bool) {
        let place = ui.ctx().content_rect().shrink(MARGIN);
        let modal = Modal::new(Id::unique("picture")).frame(egui::Frame::NONE);
        let shown = modal.show(ui.ctx(), |ui| {
            let (place, said) = ui.allocate_exact_size(place.size(), Sense::click());
            said.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, name));
            (self.paint(ui, place, 0, false), said.clicked())
        });
        (!shown.should_close() && !shown.inner.1, shown.inner.0)
    }
}

/// Decodes what came, no larger than this: it runs on the thread that talks to the core.
pub fn decode(data: &str, side: u32) -> Option<ColorImage> {
    // An address has its bytes after a comma.
    read(&BASE64_STANDARD.decode(data.rsplit(',').next()?).ok()?, side)
}

/// The same for the bytes of a file.
pub fn read(bytes: &[u8], side: u32) -> Option<ColorImage> {
    let image = image::load_from_memory(bytes).ok()?;
    let large = image.width().max(image.height()) > side;
    let image = if large { image.resize(side, side, FilterType::Triangle) } else { image }.into_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, image.as_raw()))
}

/// Lets go of what is no longer on screen.
pub fn sweep(ctx: &egui::Context) {
    let now = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Known>(Id::NULL).retain(|_, (seen, _)| *seen + KEPT > now));
}
