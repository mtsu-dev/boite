//! How heavy Chromium draws a letter, by its colour: its library Skia has a table for each of eight brightnesses
//! (`src/core/SkMaskGamma.cpp`), which takes the page behind to be the opposite of the letter, and makes up for the blend
//! of the two in the curve of the screen. White letters come out heavier than what they cover, black ones about
//! as they are.

use egui::Color32;
use std::sync::LazyLock;

type Table = [u8; 256];

/// The contrast of Chromium on Windows (`SK_GAMMA_CONTRAST` in its `skia/BUILD.gn`), with the curve of sRGB.
const CONTRAST: f32 = 1.0;

static TABLES: LazyLock<[Table; 8]> = LazyLock::new(|| std::array::from_fn(|class| table(whole(class as u32) as u8)));

/// Three bits, spread over the eight of a colour.
fn whole(bits: u32) -> u32 {
    bits << 5 | bits << 2 | bits >> 1
}

/// Which table a colour takes, whatever shows through it. Each part is cut to three bits before the brightness is
/// taken, as in Skia: `setLuminanceColor` keeps `SkMaskGamma::CanonicalColor`, and `PreprocessRec` reads it from there.
pub fn class(ink: Color32) -> u8 {
    let alpha = u32::from(ink.a());
    if alpha == 0 {
        return 0;
    }
    let part = |part: u8| whole(((u32::from(part) * 255 + alpha / 2) / alpha).min(255) >> 5);
    ((part(ink.r()) * 54 + part(ink.g()) * 183 + part(ink.b()) * 19) >> 8 >> 5) as u8
}

/// What is drawn of a pixel that a letter covers this much.
pub fn drawn(class: u8, covered: u8) -> u8 {
    TABLES[usize::from(class & 7)][usize::from(covered)]
}

fn linear(value: f32) -> f32 {
    if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
}

fn encoded(value: f32) -> f32 {
    if value <= 0.003_130_8 { value * 12.92 } else { 1.055 * value.powf(1.0 / 2.4) - 0.055 }
}

/// `SkTMaskGamma_build_correcting_lut`.
fn table(brightness: u8) -> Table {
    let ink = f32::from(brightness) / 255.0;
    let page = 1.0 - ink;
    let (bright_ink, bright_page) = (linear(ink), linear(page));
    let contrast = CONTRAST * bright_page;
    std::array::from_fn(|covered| {
        let covered = covered as f32 / 255.0;
        let covered = covered + (1.0 - covered) * contrast * covered;
        let blended = encoded(bright_ink * covered + bright_page * (1.0 - covered));
        ((blended - page) / (ink - page) * 255.0).round().clamp(0.0, 255.0) as u8
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_full_stays_full_and_more_is_never_less() {
        for table in TABLES.iter() {
            assert_eq!((table[0], table[255]), (0, 255));
            assert!(table.is_sorted());
        }
    }

    #[test]
    fn a_colour_takes_the_table_of_its_brightness() {
        assert_eq!([Color32::BLACK, Color32::WHITE].map(class), [0, 7]);
        // Half of it shows the page: it is the same white.
        assert_eq!(class(Color32::WHITE.gamma_multiply(0.5)), 7);
        assert_eq!(class(Color32::from_rgb(245, 158, 11)), 4);
    }

    /// White on black has no contrast left to add: it is the curve of the screen alone.
    #[test]
    fn white_letters_follow_the_curve_of_the_screen() {
        assert_eq!(drawn(7, 55), (255.0 * encoded(55.0 / 255.0)).round() as u8);
        // On white it is that curve and a contrast that makes up for it, but for a little.
        assert!((112..=128).contains(&drawn(0, 128)), "{}", drawn(0, 128));
    }
}
