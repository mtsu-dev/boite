//! The night over the city: its stars, a planet with a ring, and its clouds.

use super::draft::{Draft, Layer, Night, PAD, layer};
use crate::backdrop::{
    Page,
    hue::{Chance, Rgb, mix},
    sums::{count, sin, square},
};
use std::f64::consts::PI;

/// The sky, and the stars that twinkle.
pub fn sky(of: Night, chance: &mut Chance) -> (Layer, Vec<[f64; 3]>) {
    let mut stars = Vec::new();
    let layer = layer(of, chance, -PAD, 0.0, |draft| {
        fades(draft);
        for i in 0..(of.w * 0.41).ceil() as usize {
            let (x, y) = (draft.pick(of.w), draft.pick(109.0));
            let strong = (0.12 + draft.some() * 0.55) * if y < 78.0 { 1.0 } else { 0.42 };
            let ink = if of.page.dark { of.lamp } else { of.page.accent };
            draft.veil([x, y, 1.0, 1.0], ink, strong);
            if i % 27 == 0 && y < 80.0 {
                draft.veil([x - 1.0, y, 3.0, 1.0], ink, 0.35);
                draft.veil([x, y - 2.0, 1.0, 5.0], ink, 0.32);
            }
            if i % 13 == 0 {
                let phase = draft.some() * 7.0;
                stars.push([x, y, phase]);
            }
        }
        planet(draft);
        clouds(draft);
    });
    (layer, stars)
}

fn fades(draft: &mut Draft) {
    let of = draft.of;
    let Page { paper, accent, dark, phone, .. } = of.page;
    let tall = of.h + 2.0 * PAD;
    let at = |over: f64| (of.track - over + PAD) / tall;
    draft.band(
        [-PAD, -PAD, of.w + 2.0 * PAD, tall],
        &[
            (0.0, of.base(0.2, 0.3), 1.0),
            (0.24, of.base(0.035, 0.075), 1.0),
            (0.36, paper, 1.0),
            (at(if phone { 74.0 } else { 95.0 }), paper, 1.0),
            (at(54.0), of.base(0.3, 0.18), 1.0),
            (at(19.0), of.base(0.67, 0.34), 1.0),
            (1.0, of.base(0.26, 0.26), 1.0),
        ],
    );
    if !phone {
        draft.glow(45.0, 133.0, [109.0, 137.0], accent, if dark { 0.17 } else { 0.09 });
        draft.glow(of.w - 56.0, 160.0, [91.0, 144.0], accent, if dark { 0.19 } else { 0.09 });
    }
}

/// The half of its ring that is before it, or behind.
fn orbit(draft: &mut Draft, [mx, my, radius]: [f64; 3], front: bool) {
    let (accent, reach) = (draft.of.page.accent, radius * 2.15);
    let ink = if front { draft.of.lamp } else { accent };
    for x in count((reach * 4.0) as usize + 1).map(|nth| nth * 0.5 - reach) {
        let bow = (1.0 - square(x / reach)).max(0.0).sqrt() * radius * 0.29;
        let y = -x * 0.31 + if front { bow } else { -bow };
        draft.veil([mx + x, my + y, 1.0, 1.0], ink, if front { 0.78 } else { 0.51 });
        if x.abs() < radius * 1.82 {
            draft.veil([mx + x * 0.94, my + y * 0.94, 1.0, 1.0], accent, 0.4);
        }
    }
}

fn planet(draft: &mut Draft) {
    let of = draft.of;
    let Page { paper, accent, dark, phone, .. } = of.page;
    let [mx, my, radius] = if phone { [134.0, 55.0, 19.0] } else { [444.0, 57.0, 25.0] };
    draft.glow(mx, my, [radius * 4.4, radius * 3.8], accent, if dark { 0.29 } else { 0.24 });
    draft.glow(mx, my, [radius * 1.6; 2], accent, 0.19);
    orbit(draft, [mx, my, radius], false);
    for y in count(2 * radius as usize + 1).map(|y| y - radius) {
        let span = (square(radius) - y * y).sqrt().floor();
        let q = (y + radius) / (2.0 * radius);
        let lit = if dark { mix(of.lamp, accent, q) } else { mix(accent, paper, q * 0.54) };
        let shade = of.base(0.165 + 0.16 * q, 0.09 + 0.2 * q);
        let night = super::draft::near(span * (0.51 - 0.28 * q) + y * 0.33);
        let (left, whole) = (mx - span, span * 2.0 + 1.0);
        draft.rect([left, my + y, whole, 1.0], shade);
        draft.veil([left, my + y, (span + night + 1.0).clamp(0.0, whole), 1.0], lit, 0.94);
        if y > 0.0 && y % 3.0 == 0.0 {
            draft.veil([left, my + y, whole, 1.0], shade, q * 0.55);
        }
        if y > -radius * 0.77 && y < -radius * 0.5 {
            draft.veil([left, my + y, span + night, 1.0], of.light, 0.17);
        }
        if y > 1.0 {
            let along = (square(radius) - square(y - 1.0)).sqrt().floor();
            draft.veil([mx + span, my + y, (along - span).max(1.0), 1.0], accent, 0.32);
        }
        if y < 0.0 {
            draft.veil([left, my + y, 1.0, 1.0], of.light, 0.58);
        }
    }
    orbit(draft, [mx, my, radius], true);
    draft.disc(mx - radius - 13.0, my - 7.0, 1.0, of.lamp);
    draft.glow(mx - radius - 13.0, my - 7.0, [6.0; 2], accent, 0.34);
    cloud(draft, [mx - radius * 2.0, my + radius - 3.0, radius * 2.0, 4.0], accent, 0.12);
    let shade = if dark { of.night } else { paper };
    cloud(draft, [mx + radius * 0.33, my + radius - 6.0, radius * 2.0, 3.0], shade, 0.42);
}

fn clouds(draft: &mut Draft) {
    let of = draft.of;
    let Page { accent, dark, phone, .. } = of.page;
    if phone {
        cloud(draft, [1.0, 72.0, 59.0, 8.0], accent, 0.075);
    } else {
        cloud(draft, [67.0, 62.0, 105.0, 8.0], accent, 0.075);
        cloud(draft, [219.0, 42.0, 70.0, 4.0], accent, 0.075);
    }
    for _ in 0..if phone { 7 } else { 19 } {
        let x = draft.pick(of.w + 60.0) - 60.0;
        let y = of.track - 43.0 - draft.pick(if phone { 15.0 } else { 29.0 });
        let size = [20.0 + draft.pick(72.0), 3.0 + draft.pick(8.0)];
        cloud(draft, [x, y, size[0], size[1]], accent, 0.12);
    }
    for _ in 0..if phone { 3 } else { 6 } {
        let x = draft.pick(of.w);
        draft.glow(x, of.track - 29.0, [66.0, 33.0], of.light, if dark { 0.12 } else { 0.42 });
    }
}

fn cloud(draft: &mut Draft, [x, y, long, tall]: [f64; 4], ink: Rgb, alpha: f64) {
    for j in count((long / 3.0).ceil() as usize).map(|j| j * 3.0) {
        let much = (0.5 + 0.5 * sin(j * 0.16)) * sin(PI * j / long);
        let rise = 1.0 + (tall * (0.45 + much) * (0.32 + draft.some() * 0.55)).floor();
        let wide = 4.0 + draft.pick(14.0);
        draft.veil([x + j, y - rise, wide, rise], ink, alpha * 0.38);
        if draft.some() < 0.42 {
            let wide = 4.0 + draft.pick(12.0);
            draft.veil([x + j - 6.0, y - rise - 1.0, wide, 1.0], ink, alpha);
        }
    }
    draft.veil([x + long * 0.16, y + 2.0, long * 0.84, 1.0], ink, alpha * 0.67);
}
