//! What is near on both sides: the shops and their signs, and the cables over them.

use super::draft::{Draft, Layer, Night, PAD, layer};
use crate::backdrop::{Page, hue::Chance, sums::count};

/// Letters of no language.
const RUNES: [[u32; 7]; 5] = [
    [0b0001000, 0b1111111, 0b0100100, 0b0111110, 0b0000100, 0b0001000, 0b0110000],
    [0b0100100, 0b1111111, 0b0100100, 0b0111111, 0b0101001, 0b0101011, 0b0010000],
    [0b0010000, 0b1111110, 0b0010010, 0b0010110, 0b0110000, 0b1010010, 0b0011110],
    [0b1110111, 0b0010101, 0b1110101, 0b1001111, 0b1110001, 0b0010011, 0b0110000],
    [0b0010100, 0b1111111, 0b0010100, 0b0011100, 0b1110111, 0b0010100, 0b0110110],
];
const CAT: [u32; 13] = [
    0b01000000000000010,
    0b01100000000000110,
    0b01110000000001110,
    0b01111100000111110,
    0b01111111111111110,
    0b11111111111111111,
    0b11111111111111111,
    0b11100111111100111,
    0b11110011111001111,
    0b11111111011111111,
    0b01111111111111110,
    0b00111111111111100,
    0b00001111111110000,
];

/// Where one is, and whether all of it is lit.
pub struct Sign {
    pub place: [f64; 4],
    pub lit: bool,
}

/// The shops, and their signs, which are brighter near the pointer.
pub fn shop(of: Night, chance: &mut Chance) -> (Layer, Vec<Sign>) {
    let mut signs = Vec::new();
    let layer = layer(of, chance, -PAD, 11.0, |draft| {
        if of.page.phone {
            signs.push(sign(draft, [9.0, 224.0], 1.0, false, 0));
            signs.push(sign(draft, [of.w - 24.0, 232.0], 1.0, true, 3));
        } else {
            left(draft, &mut signs);
            right(draft, &mut signs);
        }
        cables(draft);
        pools(draft);
    });
    (layer, signs)
}

fn left(draft: &mut Draft, signs: &mut Vec<Sign>) {
    let Night { shadow, seam, .. } = draft.of;
    draft.block([-17.0, 139.0, 55.0, 204.0], shadow, 0.58);
    draft.ducts(24.0, 147.0, 3);
    draft.block([-5.0, 219.0, 62.0, 131.0], draft.of.steel(0.045), 0.58);
    draft.ledge(-3.0, 216.0, 62.0);
    draft.rail(-1.0, 212.0, 51.0, seam);
    draft.junction(15.0, 208.0, 15.0);
    draft.ducts(27.0, 224.0, 4);
    signs.push(sign(draft, [44.0, 145.0], 2.0, false, 0));
    cat(draft, 55.0, 129.0);
    signs.push(sign(draft, [8.0, 189.0], 1.0, true, 2));
}

fn right(draft: &mut Draft, signs: &mut Vec<Sign>) {
    let Night { w, night, shadow, seam, page: Page { accent, .. }, .. } = draft.of;
    draft.block([w - 45.0, 203.0, 65.0, 136.0], shadow, 0.58);
    draft.ducts(w - 41.0, 208.0, 3);
    draft.ledge(w - 48.0, 242.0, 65.0);
    signs.push(sign(draft, [w - 61.0, 183.0], 2.0, true, 3));
    signs.push(sign(draft, [w - 27.0, 161.0], 1.0, false, 1));
    draft.block([w - 82.0, 261.0, 64.0, 90.0], seam, 0.58);
    draft.rail(w - 82.0, 257.0, 62.0, seam);
    draft.junction(w - 37.0, 253.0, 17.0);
    draft.ledge(w - 86.0, 274.0, 81.0);
    draft.veil([w - 80.0, 264.0, 44.0, 6.0], accent, 0.76);
    count(9).for_each(|i| draft.veil([w - 79.0 + i * 5.0, 264.0, 1.0, 6.0], night, 0.77));
    draft.glow(w - 56.0, 268.0, [34.0, 11.0], accent, 0.21);
}

fn sign(draft: &mut Draft, [x, y]: [f64; 2], size: f64, lit: bool, first: usize) -> Sign {
    let Night { night, lamp, neon, edge, shadow, seam, page: Page { accent, .. }, .. } = draft.of;
    let (wide, tall) = (7.0 * size + 8.0, 29.0 * size + 9.0);
    [6.0, tall - 11.0].into_iter().for_each(|i| draft.rect([x - 4.0, y + i, wide + 8.0, 4.0], night));
    draft.rect([x - 2.0, y - 2.0, wide + 4.0, tall + 4.0], night);
    draft.rect([x - 1.0, y - 1.0, wide + 2.0, tall + 2.0], edge);
    draft.rect([x, y, wide, tall], if lit { neon } else { shadow });
    if !lit {
        draft.veil([x + 1.0, y + 1.0, wide - 2.0, tall - 2.0], accent, 0.9);
        draft.rect([x + 2.0, y + 2.0, wide - 4.0, tall - 4.0], shadow);
    }
    for nth in 0..3 {
        let y = y + 4.0 + nth as f64 * 10.0 * size;
        if !lit {
            draft.glow(x + wide / 2.0, y + 4.0 * size, [wide * 0.7, 6.0 * size], accent, 0.35);
        }
        let ink = if lit { shadow } else { lamp };
        draft.marks([x + 4.0, y], 7, &RUNES[(first + nth) % RUNES.len()], ink, size);
    }
    for j in count((tall / 3.0).ceil() as usize) {
        draft.veil([x + 1.0, y + j * 3.0, wide - 2.0, 1.0], night, 0.12);
    }
    let under = if lit { seam } else { neon };
    draft.rect([x + 4.0, y + tall - 5.0, wide - 8.0, 1.0], under);
    draft.rect([x + 4.0, y + tall - 3.0, 3.0, 1.0], under);
    draft.glow(x + wide / 2.0, y + tall / 2.0, [wide * 1.35, tall * 0.82], accent, if lit { 0.29 } else { 0.16 });
    Sign { place: [x, y, wide, tall], lit }
}

fn cat(draft: &mut Draft, x: f64, y: f64) {
    let Night { night, lamp, neon, shadow, page: Page { accent, .. }, .. } = draft.of;
    draft.disc(x, y, 13.0, night);
    draft.disc(x, y, 12.0, neon);
    draft.disc(x, y, 11.0, shadow);
    draft.marks([x - 8.0, y - 7.0], 17, &CAT, lamp, 1.0);
    draft.glow(x, y, [23.0; 2], accent, 0.28);
}

pub fn mast(draft: &mut Draft, x: f64, y: f64) {
    let Night { night, edge, shadow, seam, .. } = draft.of;
    draft.rect([x - 1.0, y, 3.0, 92.0], night);
    draft.rect([x + 2.0, y + 1.0, 1.0, 91.0], seam);
    for y in [y + 4.0, y + 11.0] {
        draft.rect([x - 8.0, y, 17.0, 2.0], night);
        [-7.0, -3.0, 3.0, 7.0].into_iter().for_each(|d| draft.rect([x + d, y - 2.0, 1.0, 3.0], night));
    }
    draft.rect([x - 2.0, y + 17.0, 5.0, 7.0], shadow);
    draft.rect([x - 2.0, y + 17.0, 5.0, 1.0], edge);
    draft.rect([x - 5.0, y + 16.0, 2.0, 6.0], shadow);
}

/// From where to where one goes, how low it hangs, how dark it is, and how many clips are on it.
type Wire = ([f64; 2], [f64; 2], f64, f64, usize);

fn cables(draft: &mut Draft) {
    const POLE: f64 = 13.0;
    let Night { w, night, shadow, seam, page: Page { phone, .. }, .. } = draft.of;
    let all: &[Wire] = if phone {
        &[
            ([-PAD, 23.0], [94.0, -8.0], 14.0, 0.96, 27),
            ([-PAD, 28.0], [102.0, -9.0], 16.0, 0.88, 0),
            ([-PAD, 39.0], [90.0, -9.0], 5.0, 0.82, 0),
            ([w - 52.0, -5.0], [w + PAD, 28.0], 5.0, 0.78, 0),
        ]
    } else {
        mast(draft, POLE, 31.0);
        draft.rect([POLE - 1.0, 86.0, 3.0, 59.0], night);
        draft.rect([POLE + 2.0, 86.0, 1.0, 59.0], seam);
        &[
            ([POLE - 3.0, 79.0], [54.0, 94.0], 12.0, 0.95, 0),
            ([POLE + 2.0, 83.0], [54.0, 94.0], 13.0, 0.84, 0),
            ([-PAD, 13.0], [POLE + 7.0, 34.0], 7.0, 1.0, 19),
            ([-PAD, 18.0], [POLE + 7.0, 41.0], 9.0, 1.0, 0),
            ([POLE - 7.0, 34.0], [204.0, -8.0], 6.0, 0.93, 55),
            ([POLE + 3.0, 41.0], [216.0, -11.0], 8.0, 0.94, 0),
            ([POLE + 7.0, 34.0], [224.0, -9.0], 8.0, 0.83, 0),
            ([-PAD, 5.0], [POLE - 7.0, 41.0], 6.0, 0.81, 0),
            ([w - 72.0, -7.0], [w + 11.0, 31.0], 9.0, 0.87, 0),
            ([w - 88.0, -7.0], [w + 14.0, 39.0], 11.0, 0.87, 26),
        ]
    };
    all.iter().for_each(|(from, to, sag, alpha, clips)| draft.wire(*from, *to, *sag, night, *alpha, *clips));
    if phone {
        draft.rect([21.0, 27.0, 1.0, 5.0], night);
        draft.rect([20.0, 29.0, 3.0, 2.0], shadow);
    }
}

/// The light of the street, between the feet of the railway.
fn pools(draft: &mut Draft) {
    let Night { w, track, light, lamp, page: Page { accent, dark, phone, .. }, .. } = draft.of;
    let mut x = if phone { 43.0 } else { 125.0 };
    while x < w {
        draft.glow(x, track + 21.0, [44.0, 28.0], accent, if dark { 0.44 } else { 0.42 });
        draft.glow(x, track + 13.0, [17.0, 15.0], light, 0.25);
        for _ in 0..21 {
            let at = [x - 26.0 + draft.pick(53.0), track + 14.0 + draft.pick(21.0)];
            let (wide, alpha) = (1.0 + draft.pick(2.0), 0.34 * draft.some());
            draft.veil([at[0], at[1], wide, 1.0], lamp, alpha);
        }
        x += 102.0;
    }
}
