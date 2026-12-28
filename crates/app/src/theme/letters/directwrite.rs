//! What a letter covers, asked of DirectWrite as Chromium does through its library Skia
//! (`src/ports/SkScalerContext_win_dw.cpp`), for a page that is seen through: smooth along the line, with no colours at
//! its edges, and placed to a quarter of a pixel.

#![expect(unsafe_code, reason = "DirectWrite is only there behind its COM interfaces; each block says why it is sound")]

use super::curve;
use egui::{
    Color32, FontData,
    epaint::text::{Blob, FaceGlyphImage, FaceGlyphRequest, FaceRasterizer, Tag},
};
use skrifa::{FontRef, MetadataProvider, raw::TableProvider};
use std::{
    collections::HashMap,
    mem::ManuallyDrop,
    sync::{Arc, Mutex, OnceLock, PoisonError},
};
use windows::{
    Win32::{
        Foundation::RECT,
        Graphics::DirectWrite::{
            DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_AXIS_TAG, DWRITE_FONT_AXIS_VALUE, DWRITE_FONT_FACE_TYPE,
            DWRITE_FONT_FILE_TYPE, DWRITE_FONT_SIMULATIONS_NONE, DWRITE_GLYPH_OFFSET, DWRITE_GLYPH_RUN, DWRITE_MATRIX,
            DWRITE_MEASURING_MODE_NATURAL, DWRITE_RENDERING_MODE, DWRITE_RENDERING_MODE_ALIASED,
            DWRITE_RENDERING_MODE_NATURAL, DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC, DWRITE_TEXTURE_ALIASED_1x1,
            DWRITE_TEXTURE_CLEARTYPE_3x1, DWRITE_TEXTURE_TYPE, DWriteCreateFactory, IDWriteFactory, IDWriteFactory5,
            IDWriteFontFace, IDWriteFontFace5, IDWriteGlyphRunAnalysis, IDWriteInMemoryFontFileLoader,
        },
    },
    core::Interface,
};

struct Write {
    /// What Skia asks for the pictures: a later one has another way to, by the same name.
    first: IDWriteFactory,
    factory: IDWriteFactory5,
    memory: IDWriteInMemoryFontFileLoader,
}

/// Nothing on a Windows from before 2017, where egui draws the letters.
fn write() -> Option<&'static Write> {
    static WRITE: OnceLock<Option<Write>> = OnceLock::new();
    let open = || {
        // SAFETY: plain calls of an interface that any thread may use, on what they gave themselves.
        unsafe {
            let first: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
            let factory: IDWriteFactory5 = first.cast().ok()?;
            let memory = factory.CreateInMemoryFontFileLoader().ok()?;
            factory.RegisterFontFileLoader(&memory).ok()?;
            Some(Write { first, factory, memory })
        }
    };
    WRITE.get_or_init(open).as_ref()
}

/// Where a font is on each of its axes.
type Place = Vec<(Tag, u32)>;

struct Letters {
    file: Blob,
    index: u32,
    /// Its axes, each with its ends.
    axes: Vec<(Tag, f32, f32)>,
    smoothing: Smoothing,
    faces: Mutex<HashMap<Place, Option<IDWriteFontFace>>>,
}

/// What draws the letters of a font, or nothing when DirectWrite cannot: egui does, then.
pub fn letters(font: &FontData) -> Option<Arc<dyn FaceRasterizer>> {
    let read = FontRef::from_index(font.bytes(), font.index).ok()?;
    let axes = read.axes().iter().map(|axis| (axis.tag(), axis.min_value(), axis.max_value())).collect();
    let letters = Letters {
        file: font.font.clone(),
        index: font.index,
        axes,
        smoothing: Smoothing::of(&read),
        faces: Mutex::default(),
    };
    let own: Vec<_> = font.tweak.coords.as_ref().to_vec();
    letters.face(&own)?;
    Some(Arc::new(letters))
}

impl Letters {
    fn face(&self, axes: &[(Tag, f32)]) -> Option<IDWriteFontFace> {
        let place = self.axes.iter().filter_map(|(tag, least, most)| {
            let (_, value) = axes.iter().rev().find(|(of, _)| of == tag)?;
            Some((*tag, value.clamp(*least, *most).to_bits()))
        });
        let place: Place = place.collect();
        let mut faces = self.faces.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(face) = faces.get(&place) {
            return face.clone();
        }
        let face = if place.is_empty() {
            self.open()
        } else {
            let plain = faces.entry(Place::new()).or_insert_with(|| self.open()).clone();
            plain.and_then(|plain| moved(&plain, &place))
        };
        faces.insert(place, face.clone());
        face
    }

    /// The font as its file has it.
    fn open(&self) -> Option<IDWriteFontFace> {
        let write = write()?;
        let bytes = (*self.file).as_ref();
        // SAFETY: the address and the length are those of one slice, which the loader copies as it has no owner.
        let file = unsafe {
            let length = u32::try_from(bytes.len()).ok()?;
            write.memory.CreateInMemoryFontFileReference(&write.factory, bytes.as_ptr().cast(), length, None).ok()?
        };
        let (mut is_known, mut kind) = (false.into(), DWRITE_FONT_FILE_TYPE::default());
        let (mut face, mut count) = (DWRITE_FONT_FACE_TYPE::default(), 0);
        // SAFETY: each is written to for the time of the call.
        unsafe { file.Analyze(&mut is_known, &mut kind, Some(&mut face), &mut count) }.ok()?;
        if !is_known.as_bool() || self.index >= count {
            return None;
        }
        // SAFETY: the file is of this kind and has a font of this number, as was just seen.
        unsafe { write.factory.CreateFontFace(face, &[Some(file)], self.index, DWRITE_FONT_SIMULATIONS_NONE) }.ok()
    }

    /// The picture of a letter this way, and where it goes, unless there is nothing in it.
    fn look(
        &self,
        request: &FaceGlyphRequest<'_>,
        how: (f32, DWRITE_RENDERING_MODE),
        texture: DWRITE_TEXTURE_TYPE,
    ) -> Option<(IDWriteGlyphRunAnalysis, RECT)> {
        let (glyph, advance, offset) = (request.glyph_id, 0.0, DWRITE_GLYPH_OFFSET::default());
        let mut run = DWRITE_GLYPH_RUN {
            fontFace: ManuallyDrop::new(Some(self.face(request.axes)?)),
            fontEmSize: how.0,
            glyphCount: 1,
            glyphIndices: &glyph,
            glyphAdvances: &advance,
            glyphOffsets: &offset,
            isSideways: false.into(),
            bidiLevel: 0,
        };
        let place = DWRITE_MATRIX { m11: 1.0, m12: 0.0, m21: 0.0, m22: 1.0, dx: request.x_offset, dy: 0.0 };
        // SAFETY: one glyph, one width and one offset, as the run says, all of which outlive the call.
        let analysis = write().map(|write| unsafe {
            let measured = DWRITE_MEASURING_MODE_NATURAL;
            write.first.CreateGlyphRunAnalysis(&run, 1.0, Some(&place), how.1, measured, 0.0, 0.0)
        });
        // SAFETY: the run is not used after this.
        unsafe { ManuallyDrop::drop(&mut run.fontFace) };
        let analysis = analysis?.ok()?;
        // SAFETY: a plain question.
        let bounds = unsafe { analysis.GetAlphaTextureBounds(texture) }.ok()?;
        // Some that are very small or very large have bounds that make no sense.
        (bounds.left < bounds.right && bounds.top < bounds.bottom).then_some((analysis, bounds))
    }
}

/// The same font elsewhere on its axes.
fn moved(face: &IDWriteFontFace, place: &Place) -> Option<IDWriteFontFace> {
    let values = place.iter().map(|(tag, value)| DWRITE_FONT_AXIS_VALUE {
        axisTag: DWRITE_FONT_AXIS_TAG(u32::from_le_bytes(tag.to_be_bytes())),
        value: f32::from_bits(*value),
    });
    let values: Vec<_> = values.collect();
    // SAFETY: plain calls on an open font.
    unsafe {
        let font = face.cast::<IDWriteFontFace5>().ok()?.GetFontResource().ok()?;
        font.CreateFontFace(DWRITE_FONT_SIMULATIONS_NONE, &values).ok()?.cast().ok()
    }
}

impl FaceRasterizer for Letters {
    fn rasterize(&self, request: &FaceGlyphRequest<'_>) -> Option<FaceGlyphImage> {
        self.face(request.axes)?;
        let how = self.smoothing.at(request.ppem);
        let smooth = self.look(request, how, DWRITE_TEXTURE_CLEARTYPE_3x1);
        // Skia has those that cannot be smoothed drawn without.
        let (texture, seen) = match smooth {
            Some(seen) => (DWRITE_TEXTURE_CLEARTYPE_3x1, Some(seen)),
            None => {
                let texture = DWRITE_TEXTURE_ALIASED_1x1;
                (texture, self.look(request, (how.0, DWRITE_RENDERING_MODE_ALIASED), texture))
            }
        };
        // A space.
        let Some((analysis, bounds)) = seen else { return Some(FaceGlyphImage::default()) };
        let width = u32::try_from(bounds.right - bounds.left).ok()?;
        let height = u32::try_from(bounds.bottom - bounds.top).ok()?;
        let each = if texture == DWRITE_TEXTURE_CLEARTYPE_3x1 { 3 } else { 1 };
        let mut covered = vec![0; width as usize * height as usize * each];
        // SAFETY: the room for these bounds in this texture, whose size goes along.
        unsafe { analysis.CreateAlphaTexture(texture, &bounds, &mut covered) }.ok()?;
        let whole = covered.chunks_exact(each).map(|parts| {
            let sum: u32 = parts.iter().copied().map(u32::from).sum();
            curve::drawn(request.shade, (sum / each as u32) as u8)
        });
        Some(FaceGlyphImage { left: bounds.left, top: bounds.top, width, height, coverage: whole.collect() })
    }

    fn shade(&self, ink: Color32) -> u8 {
        curve::class(ink)
    }
}

/// What a font says of how it is smoothed, by its size: its table `gasp`.
struct Smoothing {
    /// The largest size of each step, and whether it is smoothed across the line as well. None before version 1.
    steps: Vec<(u16, bool)>,
    /// It moves its own points to the pixels.
    is_hinted: bool,
}

impl Smoothing {
    fn of(font: &FontRef<'_>) -> Self {
        const SYMMETRIC: u16 = 8;
        let gasp = font.gasp().ok().filter(|gasp| gasp.version() == 1);
        let steps = gasp.iter().flat_map(|gasp| gasp.gasp_ranges());
        Self {
            steps: steps
                .map(|step| (step.range_max_ppem(), step.range_gasp_behavior().bits() & SYMMETRIC != 0))
                .collect(),
            is_hinted: font.maxp().ok().and_then(|most| most.max_size_of_instructions()).is_some_and(|size| size != 0),
        }
    }

    /// The size and the way for so many pixels, as the constructor of `SkScalerContext_DW` has them.
    fn at(&self, ppem: f32) -> (f32, DWRITE_RENDERING_MODE) {
        let whole = (ppem + 0.5).floor();
        if let Some((_, is_symmetric)) = self.steps.iter().find(|(most, _)| whole <= f32::from(*most)) {
            let way =
                if *is_symmetric { DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC } else { DWRITE_RENDERING_MODE_NATURAL };
            (ppem, way)
        } else if ppem > 20.0 || !self.is_hinted {
            (ppem, DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC)
        } else {
            ((ppem * 64.0).round() / 64.0, DWRITE_RENDERING_MODE_NATURAL)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{super::super::faces, *};
    use egui::{FontTweak, epaint::text::VariationCoords};

    fn drawn(of: char, ppem: f32, x_offset: f32, axes: &[(Tag, f32)], shade: u8) -> FaceGlyphImage {
        let font = FontData::from_static(faces::INTER);
        let glyph = FontRef::new(faces::INTER).unwrap().charmap().map(of).unwrap().to_u32() as u16;
        let request = FaceGlyphRequest { glyph_id: glyph, ppem, x_offset, axes, shade };
        letters(&font).expect("DirectWrite opens it").rasterize(&request).expect("it draws")
    }

    fn sum(image: &FaceGlyphImage) -> u32 {
        image.coverage.iter().copied().map(u32::from).sum()
    }

    fn at(weight: f32) -> [(Tag, f32); 2] {
        [(Tag::new(b"wght"), weight), (Tag::new(b"opsz"), 14.0)]
    }

    #[test]
    fn a_letter_stands_on_its_line_in_its_size() {
        let letter = drawn('H', 40.0, 0.0, &at(400.0), 7);
        assert_eq!((letter.top + letter.height as i32).abs(), 0, "{letter:?}");
        // The capitals of Inter are 1490 of 2048 high.
        assert!((letter.height as i32 - 29).abs() <= 1, "{}", letter.height);
        assert_eq!(letter.coverage.len(), (letter.width * letter.height) as usize);
        assert!(letter.coverage.contains(&255));
    }

    #[test]
    fn a_letter_follows_its_weight_its_place_and_its_ink() {
        let plain = drawn('H', 14.0, 0.0, &at(400.0), 7);
        assert!(sum(&drawn('H', 14.0, 0.0, &at(700.0), 7)) > sum(&plain) * 6 / 5);
        assert_ne!(drawn('H', 14.0, 0.5, &at(400.0), 7), plain);
        assert_ne!(drawn('H', 14.0, 0.0, &at(400.0), 0), plain);
        let large = [(Tag::new(b"wght"), 400.0), (Tag::new(b"opsz"), 32.0)];
        assert_ne!(drawn('H', 14.0, 0.0, &large, 7), plain, "the optical size");
    }

    #[test]
    fn a_space_is_empty_and_what_is_no_font_is_left_to_egui() {
        assert_eq!(drawn(' ', 14.0, 0.0, &at(400.0), 7), FaceGlyphImage::default());
        assert!(letters(&FontData::from_static(b"no font")).is_none());
    }

    #[test]
    fn a_font_says_how_it_is_smoothed() {
        // As that of Segoe UI.
        let some = Smoothing { steps: vec![(8, true), (19, false), (u16::MAX, true)], is_hinted: true };
        assert_eq!(some.at(13.0), (13.0, DWRITE_RENDERING_MODE_NATURAL));
        assert_eq!(some.at(19.4), (19.4, DWRITE_RENDERING_MODE_NATURAL));
        assert_eq!(some.at(19.5), (19.5, DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC));
        let old = |is_hinted| Smoothing { steps: Vec::new(), is_hinted };
        assert_eq!(old(true).at(13.005), (13.0, DWRITE_RENDERING_MODE_NATURAL));
        assert_eq!(old(false).at(13.0), (13.0, DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC));
    }

    /// The font of the window itself at a weight, as `faces::fonts` installs it.
    #[test]
    fn the_axes_of_the_font_are_known_when_it_is_installed() {
        let coords = VariationCoords::new([(b"wght", 400.0)]);
        let font = FontData::from_static(faces::INTER).tweak(FontTweak { coords, ..FontTweak::default() });
        assert!(letters(&font).is_some());
    }
}
