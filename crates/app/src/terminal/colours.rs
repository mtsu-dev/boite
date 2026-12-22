//! The colours of a terminal: those of `--ansi-*` in `packages/ui/src/styles`, and what keeps a text readable.

use crate::theme::Theme;
use alacritty_terminal::{
    term::{cell::Flags, color::Colors},
    vte::ansi::{Color, NamedColor, Rgb},
};
use egui::Color32;

/// The least contrast of a text with its ground.
const READABLE: f32 = 4.5;

const DARK: [u32; 16] = [
    0x000000, 0xcd3131, 0x0dbc79, 0xe5e510, 0x2472c8, 0xbc3fbc, 0x11a8cd, 0xe5e5e5, 0x666666, 0xf14c4c, 0x23d18b,
    0xf5f543, 0x3b8eea, 0xd670d6, 0x29b8db, 0xffffff,
];
const LIGHT: [u32; 16] = [
    0x000000, 0xcd3131, 0x00a100, 0x949800, 0x0451a5, 0xbc05bc, 0x0598bc, 0x555555, 0x666666, 0xcd3131, 0x14ce14,
    0xb5ba00, 0x0451a5, 0xbc05bc, 0x0598bc, 0xa5a5a5,
];

/// Behind all that has no ground of its own.
pub fn ground(theme: &Theme) -> Color32 {
    if theme.is_dark() { theme.background } else { theme.surface_2 }
}

/// A red of the terminal: a command that failed.
pub fn failed(theme: &Theme) -> Color32 {
    of(theme, NamedColor::Red as usize)
}

/// A green of the terminal: a command that went well.
pub fn passed(theme: &Theme) -> Color32 {
    of(theme, NamedColor::Green as usize)
}

/// A colour by its place in the table of a terminal.
pub fn of(theme: &Theme, index: usize) -> Color32 {
    let grey = |value: usize| Color32::from_gray(value as u8);
    let level = |value: usize| if value == 0 { 0 } else { 55 + 40 * value as u8 };
    match index {
        0..16 => {
            let [_, red, green, blue] = if theme.is_dark() { DARK[index] } else { LIGHT[index] }.to_be_bytes();
            Color32::from_rgb(red, green, blue)
        }
        16..232 => {
            let index = index - 16;
            Color32::from_rgb(level(index / 36), level(index / 6 % 6), level(index % 6))
        }
        232..=255 => grey(8 + 10 * (index - 232)),
        257 => ground(theme),
        _ => theme.foreground,
    }
}

pub fn rgb(color: Color32) -> Rgb {
    Rgb { r: color.r(), g: color.g(), b: color.b() }
}

/// The colour of a cell. A program may have changed the table, and a bold text of one of the first eight is bright.
pub fn resolve(theme: &Theme, changed: &Colors, color: Color, flags: Flags) -> Color32 {
    let index = match color {
        Color::Spec(Rgb { r, g, b }) => return Color32::from_rgb(r, g, b),
        Color::Indexed(index) => index as usize,
        Color::Named(name) => name as usize,
    };
    let index = if index < 8 && flags.contains(Flags::BOLD) { index + 8 } else { index };
    changed[index].map_or_else(|| of(theme, index), |Rgb { r, g, b }| Color32::from_rgb(r, g, b))
}

fn light(color: Color32) -> f32 {
    let part = |value: u8| {
        let value = f32::from(value) / 255.0;
        if value <= 0.03928 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * part(color.r()) + 0.7152 * part(color.g()) + 0.0722 * part(color.b())
}

/// The same ink, darker or lighter until it can be read on this ground.
pub fn readable(ink: Color32, ground: Color32) -> Color32 {
    let under = light(ground);
    let contrast = |ink: Color32| {
        let ink = light(ink);
        (ink.max(under) + 0.05) / (ink.min(under) + 0.05)
    };
    let toward = |end: Color32| {
        let steps = (0..=20).map(|step| ink.lerp_to_gamma(end, step as f32 / 20.0));
        steps.into_iter().find(|ink| contrast(*ink) >= READABLE).unwrap_or(end)
    };
    if contrast(ink) >= READABLE {
        return ink;
    }
    let (near, far) =
        if light(ink) < under { (Color32::BLACK, Color32::WHITE) } else { (Color32::WHITE, Color32::BLACK) };
    let found = toward(near);
    if contrast(found) >= READABLE || contrast(found) >= contrast(far) { found } else { toward(far) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dark_ink_on_a_dark_ground_can_be_read() {
        let ground = Color32::from_rgb(17, 17, 20);
        for ink in [Color32::BLACK, Color32::from_rgb(36, 114, 200), Color32::from_gray(60)] {
            let found = readable(ink, ground);
            assert!((light(found) + 0.05) / (light(ground) + 0.05) >= READABLE, "{ink:?} became {found:?}");
        }
        assert_eq!(readable(Color32::WHITE, ground), Color32::WHITE, "what can be read is left as it is");
    }
}
