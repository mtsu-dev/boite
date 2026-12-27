//! The buildings that are far: the small ones in the fog, and the towers over them.

use super::draft::{Draft, Layer, Night, PAD, layer};
use crate::backdrop::{
    Page,
    hue::{Chance, Rgb, mix},
    sums::{count, sin},
};

struct District {
    step: f64,
    wide: f64,
    high: f64,
    wall: Rgb,
    rim: Rgb,
    lit: f64,
}

pub fn far(of: Night, chance: &mut Chance) -> Layer {
    let mist = of.base(0.67, 0.34);
    layer(of, chance, of.track - 119.0, 2.0, |draft| {
        let Page { paper, dark, .. } = of.page;
        let wall = of.base(0.37, 0.45);
        let first = District { step: 4.0, wide: 11.0, high: 30.0, wall, rim: mist, lit: 0.32 };
        district(draft, of.track - 25.0, &first);
        let fog = [(0.0, mist, 0.0), (0.73, of.light, if dark { 0.21 } else { 0.7 }), (1.0, mist, 0.41)];
        draft.band([-PAD, of.track - 52.0, of.w + 2.0 * PAD, 44.0], &fog);
        let wall = mix(of.steel(0.31), paper, if dark { 0.0 } else { 0.39 });
        let next = District { step: 6.0, wide: 15.0, high: 31.0, wall, rim: mist, lit: 0.45 };
        district(draft, of.track - 10.0, &next);
    })
}

fn district(draft: &mut Draft, y: f64, of: &District) {
    let Night { w, h, track, light, .. } = draft.of;
    let mut x = -PAD;
    while x < w + PAD {
        let wide = of.step + draft.pick(of.wide);
        let top = y - draft.pick(of.high) - (6.0 * sin(x * 0.049)).floor();
        let split = 1.0 + draft.pick((wide / 2.0).floor().max(1.0));
        if draft.some() < 0.51 {
            draft.rect([x + 1.0, top - 3.0, wide - 2.0, 4.0], of.wall);
        }
        if draft.some() < 0.43 {
            let up = draft.pick(8.0);
            draft.rect([x + split, top - 4.0 - up, 1.0, 15.0], of.wall);
        }
        draft.rect([x, top, wide, h - top + PAD], of.wall);
        draft.veil([x, top, split, h - top + PAD], of.rim, 0.33);
        draft.veil([x, top, wide, 1.0], of.rim, 0.71);
        let rows = 1.0 + draft.pick(3.0);
        let mut j = top + 3.0;
        while j < h.min(track + 57.0) {
            if draft.some() >= 0.2 {
                for i in count(((wide - 2.0) / 3.0).ceil().max(0.0) as usize) {
                    if draft.some() < 0.37 {
                        let size = [1.0 + draft.pick(2.0), if rows == 3.0 { 2.0 } else { 1.0 }];
                        let alpha = of.lit * draft.some();
                        draft.veil([x + 1.0 + i * 3.0, j, size[0], size[1]], light, alpha);
                    }
                }
            }
            j += rows + 2.0;
        }
        x += wide;
    }
}

pub fn skyline(of: Night, chance: &mut Chance) -> Layer {
    let Page { accent, phone, .. } = of.page;
    let mist = of.base(0.67, 0.34);
    layer(of, chance, if phone { of.track - 136.0 } else { 75.0 }, 4.0, |draft| {
        let spires: &[([f64; 3], bool)] = if phone {
            &[([36.0, 250.0, 14.0], true), ([129.0, 264.0, 9.0], false), ([143.0, 254.0, 15.0], false)]
        } else {
            hotels(draft);
            &[
                ([78.0, 229.0, 27.0], false),
                ([119.0, 265.0, 23.0], true),
                ([147.0, 278.0, 14.0], false),
                ([192.0, 293.0, 12.0], true),
                ([362.0, 284.0, 16.0], false),
                ([413.0, 269.0, 23.0], true),
                ([443.0, 280.0, 14.0], false),
                ([471.0, 235.0, 24.0], false),
            ]
        };
        spires.iter().for_each(|(at, is_grand)| spire(draft, *at, *is_grand));
        let whole = of.w + 2.0 * PAD;
        let fog = [(0.0, mist, 0.0), (0.8, accent, 0.21), (1.0, mist, 0.32)];
        draft.band([-PAD, of.track - 88.0, whole, 80.0], &fog);
        let wall = of.steel(0.115);
        let near = District { step: 9.0, wide: 20.0, high: 37.0, wall, rim: of.edge, lit: 0.51 };
        district(draft, of.track + 12.0, &near);
        let dark = [(0.0, of.night, 0.0), (0.72, of.night, 0.68), (1.0, of.night, 1.0)];
        draft.band([-PAD, of.track - 16.0, whole, 82.0], &dark);
        if phone {
            draft.rect([-PAD, of.track + 66.0, whole, of.h - of.track], of.night);
        }
    })
}

/// Slender towers behind the two that are near.
fn hotels(draft: &mut Draft) {
    let (of, accent) = (draft.of, draft.of.page.accent);
    for [x, y, wide] in
        [[61.0, 129.0, 15.0], [78.0, 164.0, 9.0], [of.w - 104.0, 159.0, 18.0], [of.w - 121.0, 195.0, 11.0]]
    {
        let wall = of.base(0.085, 0.18);
        draft.rect([x, y, wide, 290.0 - y], wall);
        draft.rect([x + 2.0, y - 6.0, wide - 5.0, 6.0], wall);
        draft.rect([x + 4.0, y - 23.0, 1.0, 18.0], wall);
        draft.veil([x + wide - 3.0, y + 1.0, 2.0, 81.0], accent, 0.11);
        draft.windows([x + 1.0, y + 4.0, wide - 2.0, 86.0], [3.0, 4.0], 0.32, 0.21);
        draft.veil([x, y, wide, 1.0], accent, 0.23);
        draft.veil([x + 4.0, y - 23.0, 1.0, 1.0], accent, 0.46);
    }
}

fn spire(draft: &mut Draft, [x, y, wide]: [f64; 3], is_grand: bool) {
    let (of, accent) = (draft.of, draft.of.page.accent);
    let body = of.steel(0.15 + 0.08 * draft.some());
    let (tall, inset) = (of.h - y + PAD, (wide * 0.22).floor());
    draft.rect([x + inset, y - 6.0, wide - 2.0 * inset, 8.0], body);
    let mast = 9.0 + draft.pick(15.0);
    draft.aerial(x + inset + 1.0, y - 6.0, mast, body, true);
    if is_grand {
        draft.aerial(x + wide - inset - 2.0, y - 6.0, 11.0, body, false);
        draft.rect([x + 2.0, y - 2.0, wide - 4.0, 2.0], of.edge);
    }
    draft.rect([x, y, wide, tall], body);
    draft.veil([x, y, inset, tall], of.night, 0.42);
    draft.veil([x + wide - 2.0, y, 2.0, tall], accent, 0.17);
    let lit = [x + inset + 1.0, y + 3.0, wide - inset - 2.0, tall.min(110.0)];
    draft.windows(lit, [3.0, 4.0], 0.51, 0.5);
    for j in count(4).map(|i| y + 8.0 + i * 14.0) {
        draft.rect([x - 1.0, j, wide + 2.0, 2.0], of.steel(0.11));
        draft.veil([x, j, wide - 2.0, 1.0], accent, 0.42);
    }
    if is_grand {
        draft.veil([x + inset, y, 1.0, 32.0], of.neon, 0.65);
        draft.veil([x + inset + 2.0, y, 1.0, 24.0], accent, 0.39);
        draft.veil([x + 1.0, y - 2.0, wide - 2.0, 1.0], of.lamp, 0.76);
        draft.glow(x + wide / 2.0, y, [wide, 6.0], accent, 0.23);
    }
}
