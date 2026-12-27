//! The two towers on the sides, with their decks, their pipes and their masts.

use super::draft::{Draft, Layer, Night, PAD, layer};
use crate::backdrop::{
    Page,
    hue::{Chance, Rgb},
    sums::count,
};

impl Draft<'_> {
    pub fn rail(&mut self, x: f64, y: f64, wide: f64, ink: Rgb) {
        self.rect([x, y, wide, 1.0], ink);
        for i in count((wide / 5.0).ceil() as usize) {
            self.rect([x + i * 5.0, y, 1.0, 5.0], ink);
        }
    }

    /// A building with a side in the shade, and windows this bright.
    pub fn block(&mut self, place: [f64; 4], face: Rgb, lit: f64) {
        let ([x, y, wide, tall], Night { edge, shadow, w, .. }) = (place, self.of);
        let (side, is_left) = ((wide * 0.29).floor().max(3.0), x < w / 2.0);
        let (front, dark) = if is_left { (x + side, x) } else { (x, x + wide - side) };
        self.rect(place, face);
        self.veil([dark, y, side, tall], shadow, 0.79);
        self.veil([front + if is_left { 0.0 } else { wide - side - 1.0 }, y, 1.0, tall], edge, 0.49);
        self.veil([x, y, wide, 1.0], edge, 0.64);
        if wide > 14.0 {
            self.windows([front + 2.0, y + 3.0, wide - side - 3.0, tall - 4.0], [4.0, 5.0], 0.54, lit);
            self.windows([dark + 1.0, y + 4.0, side - 1.0, tall - 5.0], [3.0, 5.0], 0.28, lit * 0.65);
        }
        for j in count(((tall - 10.0) / 15.0).ceil().max(0.0) as usize).map(|j| y + 10.0 + j * 15.0) {
            self.veil([x, j, wide, 2.0], shadow, 0.7);
            self.veil([front + 1.0, j + 1.0, wide - side - 2.0, 1.0], edge, 0.21);
        }
    }

    pub fn ledge(&mut self, x: f64, y: f64, wide: f64) {
        let Night { night, edge, seam, page: Page { accent, .. }, .. } = self.of;
        self.rect([x, y, wide, 5.0], night);
        self.rect([x, y, wide, 1.0], edge);
        self.rect([x + 2.0, y + 1.0, wide - 4.0, 1.0], seam);
        self.veil([x + 3.0, y + 3.0, wide - 6.0, 1.0], accent, 0.38);
        for i in count(((wide - 7.0) / 8.0).ceil() as usize) {
            self.rect([x + 4.0 + i * 8.0, y + 2.0, 2.0, 3.0], night);
        }
    }

    pub fn ducts(&mut self, x: f64, y: f64, many: usize) {
        let Night { night, edge, .. } = self.of;
        for x in count(many).map(|i| x + i * 5.0) {
            self.rect([x, y, 3.0, 21.0], night);
            self.veil([x, y, 1.0, 21.0], edge, 0.69);
            self.veil([x, y + 5.0, 3.0, 1.0], edge, 0.62);
        }
    }

    pub fn junction(&mut self, x: f64, y: f64, wide: f64) {
        let Night { shadow, edge, seam, neon, .. } = self.of;
        self.rect([x, y, wide, 8.0], shadow);
        self.veil([x, y, wide, 1.0], edge, 0.74);
        [2.0, 4.0, 6.0].into_iter().for_each(|j| self.rect([x + 1.0, y + j, wide - 2.0, 1.0], seam));
        self.veil([x + wide - 3.0, y + 2.0, 1.0, 1.0], neon, 0.77);
    }
}

pub fn towers(of: Night, chance: &mut Chance) -> Layer {
    layer(of, chance, -PAD, 7.0, |draft| {
        let (w, seam, wall) = (of.w, of.seam, of.steel(0.09));
        if of.page.phone {
            // Under the words.
            first(draft, -26.0, 205.0);
            second(draft, w + 2.0, 198.0);
            draft.block([-6.0, 229.0, 37.0, 106.0], wall, 0.58);
            draft.block([w - 31.0, 225.0, 48.0, 116.0], wall, 0.58);
            draft.wire([-8.0, 218.0], [45.0, 249.0], 8.0, seam, 0.77, 0);
            draft.wire([w - 42.0, 256.0], [w + 6.0, 204.0], 10.0, seam, 0.77, 0);
            return;
        }
        first(draft, 18.0, 76.0);
        second(draft, w - 65.0, 105.0);
        draft.block([-11.0, 106.0, 43.0, 161.0], of.steel(0.05), 0.58);
        draft.block([w - 34.0, 50.0, 53.0, 268.0], of.steel(0.075), 0.58);
        draft.block([w - 28.0, 33.0, 39.0, 28.0], seam, 0.58);
        draft.aerial(w - 21.0, 33.0, 28.0, of.edge, true);
        draft.veil([w - 32.0, 51.0, 2.0, 67.0], of.page.accent, 0.53);
        for i in count(3) {
            draft.rect([w - 17.0 + i * 4.0, 42.0, 3.0, 92.0], of.shadow);
            draft.veil([w - 17.0 + i * 4.0, 42.0, 1.0, 86.0 - i * 10.0], of.page.accent, 0.38);
        }
        count(3).for_each(|i| draft.ledge(w - 39.0, 89.0 + i * 21.0, 54.0));
        draft.ledge(w - 35.0, 65.0, 41.0);
        draft.junction(w - 24.0, 57.0, 20.0);
        draft.block([w - 55.0, 157.0, 62.0, 174.0], of.steel(0.055), 0.58);
        draft.ledge(w - 59.0, 154.0, 70.0);
        draft.block([54.0, 251.0, 35.0, 102.0], wall, 0.58);
        draft.ledge(52.0, 249.0, 38.0);
        for (from, to, sag, alpha) in [
            ([44.0, 211.0], [91.0, 225.0], 14.0, 1.0),
            ([46.0, 206.0], [93.0, 222.0], 10.0, 1.0),
            ([w - 106.0, 233.0], [w - 35.0, 173.0], 19.0, 0.87),
            ([w - 106.0, 233.0], [w - 35.0, 179.0], 21.0, 0.87),
            ([w - 90.0, 219.0], [w - 36.0, 175.0], 12.0, 0.8),
        ] {
            draft.wire(from, to, sag, seam, alpha, 0);
        }
    })
}

fn first(draft: &mut Draft, x: f64, y: f64) {
    let of = draft.of;
    let Night { night, neon, seam, shadow, page: Page { accent, .. }, .. } = of;
    let (tall, wall) = (of.h - y + PAD, of.steel(0.09));
    draft.aerial(x + 17.0, y, 45.0, seam, true);
    draft.aerial(x + 27.0, y, 27.0, of.steel(0.18), true);
    draft.aerial(x + 13.0, y, 16.0, of.steel(0.14), false);
    draft.block([x + 12.0, y - 3.0, 18.0, 24.0], wall, 0.58);
    draft.rect([x + 20.0, y - 12.0, 4.0, 14.0], seam);
    count(3).for_each(|j| draft.veil([x + 20.0, y - 9.0 + j * 3.0, 4.0, 1.0], accent, 0.67));
    draft.block([x + 4.0, y + 12.0, 32.0, tall], wall, 0.58);
    draft.block([x + 34.0, y + 32.0, 9.0, tall], of.steel(0.16), 0.58);
    draft.ledge(x + 2.0, y + 17.0, 37.0);
    for i in count(3) {
        draft.rect([x + 23.0 + i * 3.0, y + 23.0, 2.0, 44.0], night);
        let long = 28.0 + draft.pick(14.0);
        draft.veil([x + 23.0 + i * 3.0, y + 24.0, 1.0, long], accent, 0.54);
    }
    draft.rect([x + 10.0, y + 13.0, 8.0, 59.0], shadow);
    draft.veil([x + 15.0, y + 17.0, 1.0, 51.0], neon, 0.78);
    draft.veil([x + 6.0, y + 12.0, 28.0, 1.0], neon, 0.83);
    draft.glow(x + 21.0, y + 12.0, [25.0, 6.0], accent, 0.25);
    draft.rail(x - 2.0, y + 61.0, 53.0, of.steel(0.15));
    draft.ledge(x - 4.0, y + 65.0, 57.0);
    count(2).for_each(|i| draft.line([x + 47.0 + i, y + 69.0], [x + 34.0 + i, y + 85.0], night, 1.0));
    draft.block([x + 8.0, y + 70.0, 32.0, 63.0], seam, 0.58);
    draft.block([x - 13.0, y + 81.0, 34.0, tall], of.steel(0.055), 0.58);
    draft.block([x + 18.0, y + 105.0, 31.0, tall], wall, 0.58);
    draft.aerial(x + 52.0, y + 157.0, 21.0, seam, true);
    draft.block([x + 40.0, y + 154.0, 20.0, tall], seam, 0.58);
    draft.block([x + 1.0, y + 170.0, 48.0, tall], shadow, 0.58);
    draft.ducts(x + 43.0, y + 110.0, 2);
    for y in count(3).map(|j| y + 185.0 + 30.0 * j) {
        draft.ledge(x + 5.0, y, 49.0);
        draft.junction(x + 24.0, y - 8.0, 20.0);
    }
}

/// The one with decks at its top.
fn second(draft: &mut Draft, x: f64, y: f64) {
    let of = draft.of;
    let Night { night, edge, lamp, seam, shadow, page: Page { accent, .. }, .. } = of;
    let (tall, wall) = (of.h - y, of.steel(0.09));
    draft.aerial(x, y - 4.0, 53.0, of.steel(0.21), true);
    draft.rect([x - 1.0, y - 31.0, 3.0, 18.0], of.steel(0.29));
    draft.veil([x - 2.0, y - 24.0, 5.0, 3.0], accent, 0.65);
    draft.rect([x - 3.0, y - 17.0, 7.0, 30.0], seam);
    draft.rect([x - 3.0, y - 17.0, 1.0, 22.0], edge);
    draft.aerial(x - 7.0, y + 6.0, 19.0, of.steel(0.13), false);
    draft.aerial(x + 8.0, y + 6.0, 24.0, of.steel(0.15), true);
    for j in count(4) {
        let ink = of.steel(0.18 - j * 0.032);
        draft.rect([x - 5.0 - j * 2.0, y - 5.0 + j * 3.0, 11.0 + j * 4.0, 5.0], ink);
    }
    draft.block([x - 12.0, y + 4.0, 25.0, tall + PAD], of.steel(0.17), 0.58);
    for x in [x - 7.0, x - 1.0, x + 5.0] {
        draft.rect([x, y + 15.0, 3.0, 91.0], shadow);
        draft.veil([x, y + 16.0, 1.0, 70.0], edge, 0.9);
    }
    for (nth, half) in count(3).zip([16.0, 22.0, 18.0]) {
        let (y, is_main) = (y + 6.0 + nth * 7.0, nth == 1.0);
        draft.rect([x - half, y, 2.0 * half + 1.0, 5.0], night);
        draft.rect([x - half + 2.0, y - 1.0, 2.0 * half - 3.0, 1.0], edge);
        draft.veil([x - half + 2.0, y + 1.0, 2.0 * half - 3.0, 2.0], accent, 0.52);
        for j in count(((half * 2.0 - 4.0) / 3.0).ceil() as usize) {
            draft.veil([x - half + 2.0 + j * 3.0, y + 1.0, 1.0, 2.0], night, 0.74);
        }
        draft.veil([x - half + 2.0, y + 4.0, 2.0 * half - 3.0, 1.0], if is_main { lamp } else { accent }, 0.94);
        draft.glow(x, y + 4.0, [half * 1.6, 6.0], accent, if is_main { 0.39 } else { 0.18 });
    }
    for j in count(6) {
        draft.rect([x - 15.0 + j, y + 25.0 + j * 2.0, 31.0 - j * 2.0, 2.0], of.steel(0.2 - j * 0.02));
    }
    draft.block([x - 15.0, y + 78.0, 33.0, tall], seam, 0.58);
    draft.veil([x - 10.0, y + 37.0, 1.0, 53.0], accent, 0.78);
    draft.ledge(x - 18.0, y + 74.0, 37.0);
    draft.block([x - 25.0, y + 142.0, 27.0, tall], wall, 0.58);
    draft.block([x - 33.0, y + 173.0, 18.0, tall], seam, 0.58);
    draft.ducts(x - 21.0, y + 145.0, 2);
}
