//! Pictures of windows: cut, made smaller, put side by side and written as a PNG or a JPEG.

use crate::error::{Error, Result, refuse};
use api::windows::{Crop, Size, Thumbnail, USUAL, Unit};
use base64::prelude::{BASE64_STANDARD, Engine};
use image::{GenericImageView as _, ImageFormat, Rgb, RgbImage, codecs::jpeg::JpegEncoder, imageops};
use std::io::Cursor;

/// The longest side a picture may be asked for in, and that of the small one of a card.
const LARGEST: u32 = 16_384;
const SMALL: u32 = 320;
/// How wide a sheet of a clip is at the most.
const WIDEST: u32 = 8192;
/// Around the pictures of a sheet, and below each for its label.
const GAP: u32 = 8;
const LABEL: u32 = 22;
/// How large a dot of a letter is.
const DOT: u32 = 2;
/// A window has something in it once one of these many pixels of it is not black.
const LOOKED_AT: usize = 65_536;

pub fn size(picture: &RgbImage) -> Size {
    Size { width: picture.width(), height: picture.height() }
}

/// The longest side that was asked for, 0 for that of the window.
pub fn longest(asked: Option<u32>) -> Result<u32> {
    match asked.unwrap_or(USUAL) {
        ..=LARGEST => Ok(asked.unwrap_or(USUAL)),
        _ => Err(Error::Invalid(format!("max: expected 0 to {LARGEST} pixels"))),
    }
}

/// What a window that the machine draws past us looks like: a game that has the whole screen, a protected film.
pub fn is_black(picture: &RgbImage) -> bool {
    let step = (picture.pixels().len() / LOOKED_AT).max(1);
    picture.pixels().step_by(step).all(|pixel| pixel.0.iter().all(|part| *part <= 8))
}

/// The size it has once its longest side fits. It never grows, and 0 leaves it as it is.
pub fn fitted(picture: &RgbImage, most: u32) -> Size {
    let Size { width, height } = size(picture);
    let share = match width.max(height) {
        longest if most > 0 && longest > most => f64::from(most) / f64::from(longest),
        _ => 1.0,
    };
    let side = |side: u32| ((f64::from(side) * share).round() as u32).max(1);
    Size { width: side(width), height: side(height) }
}

pub fn fit(picture: RgbImage, most: u32) -> RgbImage {
    let Size { width, height } = fitted(&picture, most);
    if (width, height) == picture.dimensions() { picture } else { imageops::thumbnail(&picture, width, height) }
}

/// A part that makes sense, whatever the size of the window is.
pub fn check(crop: Crop) -> Result<Crop> {
    let Crop { x, y, width, height, unit } = crop;
    let is_right = match unit {
        Unit::Px => [x, y, width, height].iter().all(|side| side.fract() == 0.0 && (0.0..=32_768.0).contains(side)),
        // The ends of what a person types in thirds do not quite meet.
        Unit::Fraction => x >= 0.0 && y >= 0.0 && x + width <= 1.000_001 && y + height <= 1.000_001,
    };
    if !is_right || width <= 0.0 || height <= 0.0 {
        let expected = "expected whole pixels, or fractions of the window from 0 to 1, with a width and a height";
        return Err(Error::Invalid(format!("crop: {expected}")));
    }
    Ok(crop)
}

pub fn cut(picture: &RgbImage, crop: Crop) -> Result<RgbImage> {
    let Size { width, height } = size(picture);
    let of = |side: u32| if crop.unit == Unit::Fraction { f64::from(side) } else { 1.0 };
    let at = |part: f64, side: u32| ((part * of(side)).round() as u32).min(side);
    let (x, y) = (at(crop.x, width), at(crop.y, height));
    let (wide, high) = (at(crop.width, width).min(width - x), at(crop.height, height).min(height - y));
    if wide == 0 || high == 0 {
        refuse!("This part lies outside of the window, which is {width}x{height}.");
    }
    Ok(imageops::crop_imm(picture, x, y, wide, high).to_image())
}

pub fn png(picture: &RgbImage) -> Result<Vec<u8>> {
    let mut bytes = Cursor::new(vec![]);
    picture.write_to(&mut bytes, ImageFormat::Png)?;
    Ok(bytes.into_inner())
}

pub fn jpeg(picture: &RgbImage, quality: u8) -> Result<String> {
    let mut bytes = vec![];
    picture.write_with_encoder(JpegEncoder::new_with_quality(&mut bytes, quality))?;
    Ok(BASE64_STANDARD.encode(bytes))
}

pub fn thumbnail(picture: RgbImage) -> Result<Thumbnail> {
    let picture = fit(picture, SMALL);
    Ok(Thumbnail { data: jpeg(&picture, 60)?, size: size(&picture) })
}

/// The pictures of a clip, side by side, each with its number and its time below.
pub struct Sheet {
    all: RgbImage,
    tile: Size,
    columns: u32,
    laid: u32,
}

impl Sheet {
    /// For `count` pictures of a window of this size.
    pub fn new(count: u32, source: Size, most: u32) -> Self {
        let columns = f64::from(count).sqrt().ceil() as u32;
        let gaps = (columns + 1) * GAP;
        let across = if most == 0 { columns * source.width + gaps } else { most }.min(WIDEST);
        let width = (across.saturating_sub(gaps) / columns).clamp(source.width.min(16), source.width);
        let height = (u64::from(source.height) * u64::from(width) / u64::from(source.width)).max(1) as u32;
        let rows = count.div_ceil(columns);
        let whole = (columns * width + gaps, rows * (height + LABEL) + (rows + 1) * GAP);
        let all = RgbImage::from_pixel(whole.0, whole.1, Rgb([32; 3]));
        Self { all, tile: Size { width, height }, columns, laid: 0 }
    }

    /// The window can have another size than it had when the clip began.
    pub fn lay(&mut self, picture: &RgbImage, seconds: f64) {
        let Size { width, height } = self.tile;
        let (x, y) =
            (GAP + self.laid % self.columns * (width + GAP), GAP + self.laid / self.columns * (height + LABEL + GAP));
        let share =
            f64::min(f64::from(width) / f64::from(picture.width()), f64::from(height) / f64::from(picture.height()));
        let side = |side: u32| ((f64::from(side) * share.min(1.0)).round() as u32).max(1);
        let small = imageops::thumbnail(picture, side(picture.width()), side(picture.height()));
        imageops::replace(&mut self.all, &small, x.into(), y.into());
        self.laid += 1;
        self.write(&format!("#{}  {seconds:.2}s", self.laid), x + 2, y + height + 4);
    }

    fn write(&mut self, label: &str, x: u32, y: u32) {
        for (letter, x) in label.chars().zip((x..).step_by(6 * DOT as usize)) {
            for (row, dots) in (0..).zip(dots(letter)) {
                for column in (0..5).filter(|column| dots & (0x80 >> column) != 0) {
                    let dot = (0..DOT * DOT).map(|n| (x + column * DOT + n % DOT, y + row * DOT + n / DOT));
                    for (x, y) in dot.filter(|(x, y)| self.all.in_bounds(*x, *y)).collect::<Vec<_>>() {
                        self.all.put_pixel(x, y, Rgb([235; 3]));
                    }
                }
            }
        }
    }

    pub fn into_picture(self) -> RgbImage {
        self.all
    }
}

/// Seven rows of five dots, from the left bit on. A label has no other letters, and needs no font of the machine.
fn dots(letter: char) -> [u8; 7] {
    match letter {
        '0' => [0x70, 0x88, 0x98, 0xa8, 0xc8, 0x88, 0x70],
        '1' => [0x20, 0x60, 0x20, 0x20, 0x20, 0x20, 0x70],
        '2' => [0x70, 0x88, 0x08, 0x10, 0x20, 0x40, 0xf8],
        '3' => [0xf8, 0x10, 0x20, 0x10, 0x08, 0x88, 0x70],
        '4' => [0x10, 0x30, 0x50, 0x90, 0xf8, 0x10, 0x10],
        '5' => [0xf8, 0x80, 0xf0, 0x08, 0x08, 0x88, 0x70],
        '6' => [0x30, 0x40, 0x80, 0xf0, 0x88, 0x88, 0x70],
        '7' => [0xf8, 0x08, 0x10, 0x20, 0x40, 0x40, 0x40],
        '8' => [0x70, 0x88, 0x88, 0x70, 0x88, 0x88, 0x70],
        '9' => [0x70, 0x88, 0x88, 0x78, 0x08, 0x10, 0x60],
        '#' => [0x50, 0x50, 0xf8, 0x50, 0xf8, 0x50, 0x50],
        '.' => [0, 0, 0, 0, 0, 0x60, 0x60],
        's' => [0, 0, 0x70, 0x80, 0x70, 0x08, 0xf0],
        _ => [0; 7],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_cut_in_pixels_or_in_fractions() {
        let picture = RgbImage::from_fn(100, 50, |x, _| Rgb([if x < 50 { 0 } else { 255 }; 3]));
        let crop = |x, y, width, height, unit| Crop { x, y, width, height, unit };
        let half = cut(&picture, check(crop(0.5, 0.0, 0.5, 1.0, Unit::Fraction)).unwrap()).unwrap();
        assert_eq!((half.width(), half.height(), half.get_pixel(0, 0).0), (50, 50, [255; 3]));
        // What is asked for past the edge ends there.
        let corner = cut(&picture, check(crop(90.0, 40.0, 40.0, 40.0, Unit::Px)).unwrap()).unwrap();
        assert_eq!((corner.width(), corner.height()), (10, 10));
        assert!(cut(&picture, crop(100.0, 0.0, 5.0, 5.0, Unit::Px)).is_err());
        for wrong in [
            crop(0.5, 0.0, 0.6, 1.0, Unit::Fraction),
            crop(0.5, 0.0, 10.0, 10.0, Unit::Px),
            crop(0.0, 0.0, 0.0, 1.0, Unit::Px),
            crop(-1.0, 0.0, 5.0, 5.0, Unit::Px),
        ] {
            assert!(check(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn a_sheet_has_its_pictures_in_rows_and_fits() {
        let mut sheet = Sheet::new(5, Size { width: 640, height: 480 }, 1280);
        for n in 0..5_u8 {
            sheet.lay(&RgbImage::from_pixel(640, 480, Rgb([100 + n; 3])), f64::from(n) / 2.0);
        }
        // Three to a row, two rows.
        let (Size { width, height }, whole) = (sheet.tile, sheet.into_picture());
        assert!(whole.width() <= 1280 && whole.height() == 2 * (height + LABEL) + 3 * GAP);
        let middle = |n: u32| {
            whole.get_pixel(GAP + n % 3 * (width + GAP) + width / 2, GAP + n / 3 * (height + LABEL + GAP) + height / 2)
        };
        assert!((0..5).all(|n| middle(n).0 == [100 + n as u8; 3]));
        // Below the last there is a label, and beside it nothing.
        assert!(whole.pixels().any(|pixel| pixel.0 == [235; 3]));
        assert_eq!(middle(5).0, [32; 3]);
    }

    #[test]
    fn a_black_window_is_told_from_a_dark_one() {
        let mut picture = RgbImage::from_pixel(300, 200, Rgb([6; 3]));
        assert!(is_black(&picture));
        picture.put_pixel(150, 100, Rgb([40, 0, 0]));
        assert!(!is_black(&picture));
    }
}
