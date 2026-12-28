//! The pictures of a box and of the prompts that wait there: the core keeps them by the name of their bytes, and they
//! are asked for when something draws them.

use super::{Held, KEPT, LARGE, bytes, read};
use crate::{link::Link, store::News, theme::Theme};
use api::composer::{Asset, AssetGet};
use egui::{Color32, ColorImage, Context, CornerRadius, Id, Rect, TextureHandle, TextureOptions, Ui, Vec2, vec2};
use image::{
    RgbaImage,
    imageops::{self, FilterType},
};
use std::collections::HashMap;

/// The size of the tile of one, in points, and how much finer it is held until the screen is known.
pub const TILE: Vec2 = vec2(56.0, 42.0);
const FINER: u32 = 3;

/// One of them, as a tile or as it was made.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Stored {
    pub asset: String,
    pub whole: bool,
}

/// Those asked for, and when they were last drawn.
type Known = HashMap<Stored, (u64, Held)>;

impl Stored {
    /// Where it stands, now that something draws it: nothing when it has yet to be asked for.
    pub(super) fn held(&self, ctx: &Context) -> Option<Held> {
        let now = ctx.cumulative_pass_nr();
        ctx.data_mut(|data| {
            let (seen, held) = data.get_temp_mut_or_default::<Known>(Id::NULL).get_mut(self)?;
            *seen = now;
            Some(held.clone())
        })
    }

    /// Draws its tile, or the ground of one. Returns whether it has yet to be asked for.
    pub fn paint(&self, ui: &Ui, place: Rect, corners: impl Into<CornerRadius>) -> bool {
        let (held, corners) = (self.held(ui.ctx()), corners.into());
        match &held {
            Some(Held::There(texture, ..)) => tile(ui, texture, place, corners, 1.0),
            _ => drop(ui.painter().rect_filled(place, corners, Theme::of(ui.ctx()).surface_3)),
        }
        held.is_none()
    }

    /// Asks the core for it, unless that is done.
    pub fn fetch(self, ctx: &Context, link: &Link) {
        let asked = (ctx.cumulative_pass_nr(), Held::Asked);
        let before = ctx.data_mut(|data| {
            let known = data.get_temp_mut_or_default::<Known>(Id::NULL);
            known.contains_key(&self) || known.insert(self.clone(), asked).is_some()
        });
        if before {
            return;
        }
        link.try_ask::<AssetGet>(Asset { asset_id: self.asset.clone() }, move |answer| {
            let bytes = answer.ok().and_then(|file| bytes(&file.data));
            let image = bytes.and_then(|bytes| if self.whole { read(&bytes, LARGE) } else { small(&bytes) });
            News::Kept(self, image)
        });
    }

    /// Keeps one that came, unless nothing shows it any more.
    pub fn keep(self, ctx: &Context, image: Option<ColorImage>) {
        let held = image.map_or(Held::None, |image| {
            let made = image.source_size();
            let image = if self.whole { image } else { sharp(ctx, image) };
            Held::There(ctx.load_texture("kept", image, TextureOptions::LINEAR), made, None)
        });
        ctx.data_mut(|data| {
            let known = data.get_temp_mut_or_default::<Known>(Id::NULL).get_mut(&self);
            known.into_iter().for_each(|(_, before)| *before = held.clone());
        });
    }
}

pub(super) fn again(ctx: &Context) {
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<Known>(Id::NULL).retain(|_, (_, held)| !matches!(held, Held::None));
    });
}

pub(super) fn sweep(ctx: &Context) {
    let now = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Known>(Id::NULL).retain(|_, (seen, _)| *seen + KEPT > now));
}

/// Draws one that was made for this place.
pub fn tile(ui: &Ui, texture: &TextureHandle, place: Rect, corners: impl Into<CornerRadius>, ink: f32) {
    egui::Image::new(texture).corner_radius(corners).tint(Color32::WHITE.gamma_multiply(ink)).paint_at(ui, place);
}

/// The middle of a picture, in the shape of a tile and finer than any screen draws it.
pub fn small(bytes: &[u8]) -> Option<ColorImage> {
    let [width, height] = [TILE.x as u32 * FINER, TILE.y as u32 * FINER];
    let small = image::load_from_memory(bytes).ok()?.resize_to_fill(width, height, FilterType::Triangle).into_rgba8();
    Some(ColorImage::from_rgba_unmultiplied([width as usize, height as usize], small.as_raw()))
}

/// The same with one point of it for each of the screen: drawn from more, its lines would break up.
pub fn sharp(ctx: &Context, small: ColorImage) -> ColorImage {
    let size = (TILE * ctx.pixels_per_point()).round();
    let [width, height] = small.resolution().map(|side| side as u32);
    if size.x as u32 >= width {
        return small;
    }
    let points = small.pixels().iter().flat_map(Color32::to_srgba_unmultiplied).collect();
    let Some(whole) = RgbaImage::from_raw(width, height, points) else {
        return small;
    };
    let [width, height] = [size.x as u32, size.y as u32];
    let whole = imageops::resize(&whole, width, height, FilterType::Triangle);
    ColorImage::from_rgba_unmultiplied([width as usize, height as usize], whole.as_raw())
}
