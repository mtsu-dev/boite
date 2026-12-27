//! The railway over the street, and its train.

use super::draft::{Draft, Layer, Night, PAD, layer};
use crate::backdrop::{
    Page,
    hue::{Chance, mix},
    pen::{Sheet, sheet},
    sums::count,
};

pub fn bridge(of: Night, chance: &mut Chance) -> Layer {
    let Night { w, track, night, lamp, edge, shadow, seam, page: Page { accent, phone, .. }, .. } = of;
    layer(of, chance, track - 48.0, 14.0, |draft| {
        let mut x = if phone { 9.0 } else { 59.0 };
        while x < w + PAD {
            pier(draft, x);
            x += if phone { 65.0 } else { 101.0 };
        }
        let whole = w + 2.0 * PAD;
        draft.rect([-PAD, track, whole, 10.0], night);
        for (y, ink) in [(0.0, edge), (2.0, seam), (7.0, seam), (9.0, seam)] {
            draft.rect([-PAD, track + y, whole, 1.0], ink);
        }
        for x in count((whole / 14.0).ceil() as usize).map(|i| i * 14.0 - PAD) {
            draft.rect([x, track + 3.0, 2.0, 4.0], of.steel(0.08));
            draft.rect([x + 2.0, track + 3.0, 8.0, 1.0], shadow);
            draft.rect([x + 2.0, track + 8.0, 1.0, 2.0], night);
        }
        for x in count((whole / 7.0).ceil() as usize).map(|i| i * 7.0 - PAD) {
            draft.rect([x, track - 2.0, 1.0, 2.0], shadow);
        }
        draft.rect([-PAD, track - 2.0, whole, 1.0], shadow);
        let lamps: &[f64] = if phone { &[32.0, w - 35.0] } else { &[101.0, 261.0, 433.0] };
        for x in lamps {
            let y = track - 33.0;
            draft.rect([*x, y, 2.0, 33.0], shadow);
            draft.rect([x - 3.0, y + 1.0, 14.0, 1.0], night);
            draft.line([x + 1.0, y + 7.0], [x + 7.0, y + 1.0], shadow, 1.0);
            draft.veil([x + 7.0, y + 2.0, 3.0, 1.0], lamp, 0.85);
            draft.glow(x + 8.0, y + 3.0, [7.0; 2], accent, 0.3);
        }
    })
}

fn pier(draft: &mut Draft, x: f64) {
    let Night { w, track, night, lamp, edge, shadow, seam, page: Page { accent, .. }, .. } = draft.of;
    draft.rect([x - 5.0, track + 7.0, 11.0, 101.0], night);
    draft.rect([x + 3.0, track + 13.0, 2.0, 70.0], seam);
    draft.rect([x - 4.0, track + 14.0, 1.0, 71.0], draft.of.steel(0.1));
    for j in count(10) {
        draft.rect([x - 16.0 + j, track + 8.0 + j, 33.0 - 2.0 * j, 2.0], shadow);
    }
    draft.rect([x - 7.0, track + 19.0, 15.0, 2.0], shadow);
    draft.veil([x - 6.0, track + 20.0, 12.0, 1.0], edge, 0.49);
    if x < w - 29.0 {
        draft.rect([x + 10.0, track + 11.0, 8.0, 2.0], shadow);
        draft.veil([x + 12.0, track + 12.0, 4.0, 1.0], lamp, 0.7);
        draft.glow(x + 14.0, track + 13.0, [8.0, 5.0], accent, 0.28);
    }
}

pub struct Train {
    pub sheet: Sheet,
    pub cars: usize,
    /// How long a car is, then all of it.
    pub car: f64,
    pub long: f64,
}

pub fn train(of: Night, chance: &mut Chance) -> Train {
    let (cars, car) = if of.page.phone { (3, 44.0) } else { (5, 62.0) };
    let long = cars as f64 * car + 14.0;
    let sheet = sheet(long + 50.0, 36.0, |pen| {
        let mut draft = Draft { pen, chance, of, lights: Vec::new() };
        count(cars).for_each(|nth| carriage(&mut draft, 6.0 + nth * car, car));
        front(&mut draft, 6.0 + cars as f64 * car - 2.0);
    });
    Train { sheet, cars, car, long }
}

fn carriage(draft: &mut Draft, x: f64, long: f64) {
    let of = draft.of;
    let Night { night, light, lamp, neon, edge, shadow, seam, page: Page { accent, dark, .. }, .. } = of;
    let (metal, cabin) = (mix(accent, light, if dark { 0.17 } else { 0.46 }), mix(lamp, light, 0.48));
    let n = long - 2.0;
    for (place, ink) in [
        ([0.0, 19.0, long, 9.0], shadow),
        ([4.0, 26.0, n - 8.0, 5.0], night),
        ([7.0, 29.0, 6.0, 3.0], shadow),
        ([n - 12.0, 29.0, 6.0, 3.0], shadow),
        ([4.0, 14.0, n - 12.0, 2.0], shadow),
        ([5.0, 14.0, n - 15.0, 1.0], edge),
        ([6.0, 13.0, 9.0, 1.0], shadow),
        ([n - 16.0, 13.0, 4.0, 1.0], shadow),
        ([0.0, 16.0, n, 13.0], of.steel(0.37)),
        ([1.0, 15.0, n - 2.0, 2.0], metal),
        ([1.0, 16.0, n - 2.0, 1.0], neon),
        ([0.0, 17.0, n, 8.0], night),
        ([0.0, 25.0, n, 1.0], neon),
        ([0.0, 27.0, n, 1.0], shadow),
        ([0.0, 28.0, n, 1.0], edge),
    ] {
        draft.rect([x + place[0], place[1], place[2], place[3]], ink);
    }
    for d in [x + 4.0, x + n - 10.0] {
        draft.rect([d - 1.0, 17.0, 8.0, 11.0], of.steel(0.21));
        draft.rect([d, 18.0, 6.0, 9.0], metal);
        draft.rect([d, 18.0, 6.0, 5.0], lamp);
        draft.veil([d + 3.0, 18.0, 1.0, 9.0], shadow, 0.85);
        draft.rect([d + 1.0, 24.0, 1.0, 1.0], night);
    }
    for x in count(((n - 25.0) / 6.0).ceil() as usize).map(|j| x + 13.0 + j * 6.0) {
        let ink = if draft.some() < 0.22 { neon } else { cabin };
        draft.rect([x, 18.0, 5.0, 5.0], ink);
        draft.veil([x, 18.0, 5.0, 1.0], light, 0.72);
        if draft.some() < 0.61 {
            let d = draft.pick(3.0);
            draft.veil([x + d + 1.0, 20.0, 1.0, 2.0], seam, 0.77);
            draft.veil([x + d, 22.0, 3.0, 1.0], seam, 0.8);
        }
    }
    for _ in 0..2 {
        let d = x + draft.pick(n - 10.0);
        draft.line([d + 2.0, 18.0], [d, 22.0], light, 0.17);
        draft.line([d + 3.0, 18.0], [d + 1.0, 22.0], light, 0.17);
    }
    draft.glow(x + n / 2.0, 21.0, [n * 0.62, 8.0], accent, 0.16);
}

fn front(draft: &mut Draft, x: f64) {
    let of = draft.of;
    let Night { light, lamp, neon, edge, shadow, page: Page { accent, dark, .. }, .. } = of;
    let metal = mix(accent, light, if dark { 0.17 } else { 0.46 });
    for i in count(14) {
        let up = 16.0 + (0.72 * i).floor();
        draft.rect([x + i, up, 1.0, 29.0 - up], of.steel(0.37));
        draft.rect([x + i, up, 1.0, 1.0], metal);
        if i < 10.0 {
            draft.rect([x + i, up + 1.0, 1.0, 24.0 - up], shadow);
        }
        draft.rect([x + i, 25.0, 1.0, 1.0], neon);
        draft.rect([x + i, 28.0, 1.0, 1.0], edge);
    }
    draft.veil([x - 1.0, 20.0, 5.0, 2.0], neon, 0.34);
    draft.line([x + 4.0, 19.0], [x + 8.0, 22.0], light, 0.38);
    draft.rect([x + 9.0, 24.0, 4.0, 2.0], light);
    draft.veil([x + 12.0, 24.0, 15.0, 1.0], lamp, 0.32);
    draft.glow(x + 13.0, 24.0, [17.0, 7.0], lamp, 0.61);
    draft.glow(x + 25.0, 25.0, [29.0, 5.0], accent, 0.29);
    draft.rect([4.0, 17.0, 2.0, 10.0], edge);
    draft.rect([4.0, 24.0, 2.0, 1.0], neon);
    draft.glow(4.0, 24.0, [6.0, 3.0], accent, 0.69);
}
