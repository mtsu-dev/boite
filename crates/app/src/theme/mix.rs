//! What is worked out of colours: one between two, how far apart two are, and what can be read on a ground. The same
//! sums as `packages/ui/src/lib/color-math.ts`.

use egui::Color32;

/// The least contrast of a text with its ground.
pub const READABLE: f32 = 4.5;

pub fn rgb(colour: u32) -> Color32 {
    super::hex(colour)
}

pub fn number(colour: Color32) -> u32 {
    u32::from_be_bytes([0, colour.r(), colour.g(), colour.b()])
}

/// How a colour is written: `#7AA2F7`.
pub fn written(colour: u32) -> String {
    format!("#{colour:06X}")
}

/// The colour that a person wrote, with six digits or three.
pub fn read(text: &str) -> Option<u32> {
    let digits = text.trim().trim_start_matches('#');
    let value = u32::from_str_radix(digits, 16).ok()?;
    match digits.len() {
        6 => Some(value),
        3 => Some([8, 4, 0].iter().fold(0, |all, at| (all << 8) | ((value >> at & 0xf) * 0x11))),
        _ => None,
    }
}

/// This much of the second in the first.
pub fn mix(from: u32, to: u32, share: f32) -> u32 {
    let part = |at: usize| {
        let (from, to) = (from.to_be_bytes()[at], to.to_be_bytes()[at]);
        (f32::from(from) * (1.0 - share) + f32::from(to) * share).round() as u8
    };
    u32::from_be_bytes([0, part(1), part(2), part(3)])
}

/// The same, as an eye sees them.
pub fn blend(from: u32, to: u32, share: f32) -> Color32 {
    let (from, to) = (seen(from), seen(to));
    let [light, a, b] = [0, 1, 2].map(|at| from[at] * (1.0 - share) + to[at] * share);
    super::oklab(light, a, b)
}

/// A colour by how light it is, how strong, and its hue in degrees.
pub fn hue(light: f32, strong: f32, hue: f32) -> Color32 {
    let (b, a) = hue.to_radians().sin_cos();
    super::oklab(light, a * strong, b * strong)
}

/// How light a colour is to an eye, then how far to red and to yellow.
fn seen(colour: u32) -> [f32; 3] {
    let [_, r, g, b] = colour.to_be_bytes().map(linear);
    let l = (0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

fn linear(part: u8) -> f32 {
    let part = f32::from(part) / 255.0;
    if part <= 0.040_45 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) }
}

/// How much light a colour gives, from 0 to 1.
pub fn light(colour: u32) -> f32 {
    let [_, r, g, b] = colour.to_be_bytes().map(linear);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// From 1, the same, to 21, black on white.
pub fn contrast(one: u32, other: u32) -> f32 {
    let (one, other) = (light(one), light(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

/// The least contrast of an ink with any of these grounds.
pub fn least(ink: u32, grounds: &[u32]) -> f32 {
    grounds.iter().map(|ground| contrast(ink, *ground)).fold(21.0, f32::min)
}

/// The first on the way from one to another that will do, or the end of the way.
pub fn toward(from: u32, to: u32, does: impl Fn(u32) -> bool) -> u32 {
    (0..=100).map(|step| mix(from, to, step as f32 / 100.0)).find(|colour| does(*colour)).unwrap_or(to)
}

/// Black or white: the one that stands out most.
pub fn end(grounds: &[u32]) -> u32 {
    if least(0, grounds) > least(0xff_ff_ff, grounds) { 0 } else { 0xff_ff_ff }
}

/// The same ink, moved until it can be read on all of these grounds.
pub fn readable(ink: u32, grounds: &[u32], least_of: f32) -> u32 {
    toward(ink, end(grounds), |ink| least(ink, grounds) >= least_of)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_is_read_as_it_is_written() {
        assert_eq!(written(0x7a_a2_f7), "#7AA2F7");
        assert_eq!(
            [read(" 7aa2f7 "), read("#fa0"), read("#12"), read("blue")],
            [Some(0x7a_a2_f7), Some(0xff_aa_00), None, None]
        );
    }

    #[test]
    fn an_ink_moves_until_it_can_be_read() {
        assert!((contrast(0, 0xff_ff_ff) - 21.0).abs() < 0.01);
        let grounds = [0x1a_1b_26, 0x27_2a_3d];
        assert!(least(readable(0x44_44_44, &grounds, READABLE), &grounds) >= READABLE);
        assert_eq!(readable(0xff_ff_ff, &grounds, READABLE), 0xff_ff_ff, "what can be read is left as it is");
    }

    #[test]
    fn half_way_between_black_and_white_is_grey() {
        assert_eq!(mix(0, 0xff_ff_ff, 0.5), 0x80_80_80);
        // As the style sheets make the ink of a suggestion.
        let quiet = blend(0x21_21_24, 0xff_ff_ff, 0.55);
        assert!(quiet.r().abs_diff(146) <= 1, "{quiet:?}");
    }
}
