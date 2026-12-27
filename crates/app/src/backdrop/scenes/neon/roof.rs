//! The roofs that are nearest, and the cat that looks at the train from one of them.

use super::{
    draft::{Draft, Layer, Night, PAD, layer},
    shop::mast,
};
use crate::backdrop::{Page, hue::Chance, sums::count};

const CAT: [u32; 13] = [
    0b000100001,
    0b000110011,
    0b000111111,
    0b000111111,
    0b000011110,
    0b000011100,
    0b000111100,
    0b001111100,
    0b011111100,
    0b011111110,
    0b111111110,
    0b111111110,
    0b111111111,
];

/// Where the cat sits.
pub fn seat(of: &Night) -> [f64; 2] {
    if of.page.phone { [43.0, of.track + 23.0] } else { [125.0, of.track + 27.0] }
}

pub fn roof(of: Night, chance: &mut Chance) -> Layer {
    let Night { w, track, night, neon, page: Page { accent, phone, .. }, .. } = of;
    layer(of, chance, track - 104.0, 20.0, |draft| {
        let ([cx, cy], right) = (seat(&of), w - if phone { 25.0 } else { 75.0 });
        rooftop(draft, -PAD, track - 8.0, cx - 31.0 + PAD);
        rooftop(draft, -PAD, cy, cx + 13.0 + PAD);
        rooftop(draft, right, track + 8.0, w + PAD - right);
        rooftop(draft, right + 32.0, track - 36.0, 61.0);
        rooftop(draft, right - 27.0, track + 37.0, 87.0);
        draft.rail(-PAD, track - 13.0, cx - 34.0 + PAD, night);
        draft.rail(right - 23.0, track + 32.0, 37.0, night);
        if !phone {
            left(draft, [cx, cy]);
            far(draft, right, [cx, cy]);
            rooms(draft, right);
        }
        draft.marks([cx - 5.0, cy - 13.0], 9, &CAT, night, 1.0);
        draft.veil([cx - 2.0, cy - 11.0, 1.0, 2.0], accent, 0.41);
        draft.veil([cx + 2.0, cy - 8.0, 1.0, 5.0], accent, 0.32);
        draft.veil([cx + 3.0, cy - 12.0, 1.0, 2.0], neon, 0.65);
    })
}

fn rooftop(draft: &mut Draft, x: f64, y: f64, wide: f64) {
    let Night { h, night, edge, shadow, seam, .. } = draft.of;
    draft.rect([x, y, wide, h - y + PAD], night);
    draft.rect([x, y, wide, 2.0], edge);
    draft.rect([x, y + 1.0, wide, 1.0], seam);
    draft.rect([x + 2.0, y + 5.0, wide - 3.0, 1.0], seam);
    for x in count(((wide - 11.0) / 9.0).ceil().max(0.0) as usize).map(|i| x + 3.0 + i * 9.0) {
        let n = draft.pick(15.0);
        draft.rect([x, y + 10.0 + n, 7.0, 23.0], shadow);
        draft.veil([x + 1.0, y + 11.0 + n, 4.0, 14.0], seam, 0.5);
    }
    draft.junction(x + 3.0, y + 7.0, 14.0);
}

fn left(draft: &mut Draft, [_, cy]: [f64; 2]) {
    let Night { track, night, seam, .. } = draft.of;
    rooftop(draft, -PAD, track - 48.0, 75.0);
    draft.junction(13.0, track - 56.0, 18.0);
    mast(draft, 74.0, track - 67.0);
    draft.wire([-PAD, track - 86.0], [74.0, track - 63.0], 18.0, night, 1.0, 33);
    draft.wire([-PAD, track - 83.0], [74.0, track - 56.0], 21.0, night, 1.0, 0);
    draft.wire([74.0, track - 56.0], [95.0, track - 8.0], 8.0, night, 1.0, 0);
    draft.wire([74.0, track - 63.0], [95.0, track - 9.0], 11.0, night, 0.96, 0);
    draft.rect([78.0, track - 24.0, 9.0, 16.0], night);
    draft.rect([77.0, track - 26.0, 11.0, 2.0], seam);
    draft.rail(94.0, cy - 5.0, 21.0, night);
}

fn far(draft: &mut Draft, right: f64, [cx, cy]: [f64; 2]) {
    let Night { w, h, track, night, shadow, page: Page { accent, .. }, .. } = draft.of;
    let (pole, end) = (right + 17.0, w + PAD);
    mast(draft, pole, track - 59.0);
    draft.rect([pole + 4.0, track - 26.0, 7.0, 18.0], night);
    draft.veil([pole + 5.0, track - 25.0, 5.0, 2.0], accent, 0.72);
    draft.wire([pole - 6.0, track - 55.0], [end, track - 84.0], 18.0, night, 1.0, 0);
    draft.wire([pole + 6.0, track - 48.0], [end, track - 71.0], 10.0, night, 1.0, 21);
    draft.wire([pole - 6.0, track - 48.0], [end, track - 65.0], 17.0, night, 1.0, 0);
    draft.wire([right - 19.0, track + 35.0], [pole, track - 48.0], 15.0, night, 1.0, 0);
    rooftop(draft, right + 43.0, track - 68.0, 66.0);
    draft.ducts(right + 48.0, track - 65.0, 2);
    draft.aerial(right + 66.0, track - 68.0, 23.0, night, true);
    draft.junction(right + 22.0, track, 9.0);
    draft.wire([-PAD, track + 3.0], [cx - 22.0, cy], 14.0, shadow, 1.0, 0);
    draft.wire([right - 62.0, h + PAD], [end, track - 9.0], 14.0, night, 1.0, 0);
    draft.wire([right - 74.0, h + PAD], [end, track - 3.0], 11.0, night, 1.0, 0);
}

/// What lets the air in, and a row of rooms where someone still is.
fn rooms(draft: &mut Draft, right: f64) {
    let of = draft.of;
    let Night { track, night, neon, seam, page: Page { accent, .. }, .. } = of;
    for x in [3.0, 20.0, 37.0, right + 48.0] {
        let y = if x < right { track - 46.0 } else { track - 66.0 };
        draft.rect([x, y + 3.0, 14.0, 19.0], of.steel(0.075));
        draft.rect([x + 1.0, y + 4.0, 12.0, 3.0], of.steel(0.18));
        count(4).for_each(|j| draft.rect([x + 2.0, y + 9.0 + j * 3.0, 10.0, 1.0], seam));
    }
    for (x, lit) in [(6.0, 0.16), (21.0, 0.49), (36.0, 0.16)] {
        let x = right + x;
        draft.rect([x, track + 16.0, 12.0, 7.0], seam);
        draft.veil([x + 1.0, track + 17.0, 10.0, 4.0], accent, lit);
        draft.rect([x + 5.0, track + 17.0, 1.0, 5.0], night);
    }
    draft.glow(right + 26.0, track + 19.0, [19.0, 10.0], accent, 0.23);
    draft.rect([78.0, track - 5.0, 1.0, 26.0], seam);
    draft.rect([81.0, track - 5.0, 1.0, 26.0], seam);
    draft.glow(70.0, track + 7.0, [14.0, 9.0], accent, 0.21);
    draft.veil([64.0, track + 6.0, 9.0, 1.0], neon, 0.58);
}
