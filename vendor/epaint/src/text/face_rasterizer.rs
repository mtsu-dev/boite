//! Boite's addition: a font whose letters are drawn by something else than `skrifa` and `vello_cpu`.
//!
//! The text is shaped and laid out as before, and the atlas is the same. Only the picture of each letter
//! comes from elsewhere, for the size, the place within a pixel, the axes and the ink that it is wanted in.
//! A [`GlyphRasterizer`](super::GlyphRasterizer) cannot stand in for this: it is asked about a text, by a
//! family alone, and gives its own widths. What changed around this file is marked "Boite".

use alloc::sync::Arc;
use std::sync::OnceLock;

use ecolor::Color32;
use emath::vec2;

use crate::{
    ColorImage,
    text::{FontData, GlyphBitmap, Tag},
};

/// One letter to draw.
#[derive(Clone, Copy, Debug)]
pub struct FaceGlyphRequest<'a> {
    pub glyph_id: u16,

    /// The size of the em, in pixels.
    pub ppem: f32,

    /// How far right of the pixel its origin is: 0, 0.25, 0.5 or 0.75.
    pub x_offset: f32,

    /// Those of the font, then those of the text. The last one of an axis counts.
    pub axes: &'a [(Tag, f32)],

    /// What [`FaceRasterizer::shade`] said of its colour.
    pub shade: u8,
}

/// The picture of a letter, ready to be drawn with: nothing is done to its values.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FaceGlyphImage {
    /// Its left edge from the origin, and its top one from the baseline, in pixels: that is negative above it.
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,

    /// How much of each pixel is covered, row by row from the top.
    pub coverage: Vec<u8>,
}

impl FaceGlyphImage {
    /// `None` for one without ink.
    pub(crate) fn to_bitmap(&self) -> Option<GlyphBitmap> {
        let (width, height) = (self.width as usize, self.height as usize);
        let coverage = self.coverage.get(..width * height)?;
        if coverage.is_empty() {
            return None;
        }
        let pixels = coverage
            .iter()
            .map(|&c| Color32::from_rgba_premultiplied(c, c, c, c))
            .collect();
        Some(GlyphBitmap {
            image: ColorImage::new([width, height], pixels),
            offset_px: vec2(self.left as f32, self.top as f32),
            is_color: false,
        })
    }
}

/// Draws the letters of one font.
pub trait FaceRasterizer: Send + Sync {
    /// The picture of a letter, an empty one for a letter without ink, or `None` to have it drawn as usual.
    fn rasterize(&self, request: &FaceGlyphRequest<'_>) -> Option<FaceGlyphImage>;

    /// The colours that share a picture have the same number.
    fn shade(&self, ink: Color32) -> u8;
}

/// Finds what draws the letters of a font, by the name it is installed under and its file.
pub type FaceRasterizers = fn(&str, &FontData) -> Option<Arc<dyn FaceRasterizer>>;

static RASTERIZERS: OnceLock<FaceRasterizers> = OnceLock::new();

/// Asked of every font installed from here on, whoever brought it. The first one that is set stays.
pub fn set_face_rasterizers(find: FaceRasterizers) {
    let _is_first = RASTERIZERS.set(find);
}

pub(crate) fn face_rasterizer(name: &str, font: &FontData) -> Option<Arc<dyn FaceRasterizer>> {
    RASTERIZERS.get().and_then(|find| find(name, font))
}
