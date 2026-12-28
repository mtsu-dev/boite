//! The letters as a browser of the system draws them. On Windows that is DirectWrite, then the curve that Chromium puts
//! what it gives through. Elsewhere egui draws them.

use egui::TextFormat;

#[cfg(any(windows, test))]
mod curve;
#[cfg(windows)]
mod directwrite;

/// Has every font that is installed from here on drawn that way.
pub fn install() {
    #[cfg(windows)]
    egui::epaint::text::set_face_rasterizers(|name, font| {
        // The icons are pictures of the page, which a browser fills like any other shape.
        if name == super::faces::ICONS { None } else { directwrite::letters(font) }
    });
}

/// Sets an amount in figures that are all as wide, as the pages do with their times, their counts and their shares: one
/// that runs does not move what is beside it. What it says is enough to know it: each word is a number or a short unit.
pub fn figures(text: &str, format: &mut TextFormat) {
    let is_number = |word: &str| word.trim_start_matches(|first| "+-−~<$€(".contains(first)).starts_with(digit);
    let is_unit = |word: &str| !word.contains(digit) && word.chars().take(4).count() < 4;
    let mut words = text.split_whitespace();
    if text.contains(digit) && words.all(|word| is_number(word) || is_unit(word)) {
        format.coords.push(b"tnum", 1.0);
    }
}

fn digit(letter: char) -> bool {
    letter.is_ascii_digit()
}

#[cfg(test)]
mod tests {
    use super::{
        super::{Face, Theme},
        *,
    };
    use egui::Color32;

    #[test]
    fn every_size_has_the_spacing_of_the_body() {
        let of = |face, size| Theme::text(face, size, Color32::WHITE).extra_letter_spacing;
        assert!((of(Face::Text, 14.0) + 0.084).abs() < 1e-6);
        assert_eq!([of(Face::Title, 20.0), of(Face::Mono, 13.0)], [of(Face::Text, 14.0); 2]);
    }

    #[test]
    fn an_amount_is_known_by_what_it_says() {
        let is_set = |text: &str| {
            let mut format = TextFormat::default();
            figures(text, &mut format);
            !format.coords.as_ref().is_empty()
        };
        for amount in ["12", "3 min", "il y a 3 min", "10:02 PM", "64 %", "+12 -3", "$3.40", "1.2k", "~5 h"] {
            assert!(is_set(amount), "{amount}");
        }
        for text in ["", "min", "GPT-5.6 Sol", "3 bugs to fix", "Opus 5", "v3.0.0", "ran 128 tests"] {
            assert!(!is_set(text), "{text}");
        }
    }
}
