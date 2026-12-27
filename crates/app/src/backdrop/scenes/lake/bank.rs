//! All that stands on the bank, and the sky over it: drawn once.

use super::{
    Place,
    trees::{Rock, fir, rock},
};
use crate::backdrop::{
    Page,
    hue::{Chance, Rgb, linear, mix, paint},
    pen::{Pen, Sheet, sheet},
    sums::count,
};

const FARTHEST: [[f64; 2]; 12] = [
    [0.0, 161.0],
    [0.104, 117.0],
    [0.21, 135.0],
    [0.29, 102.0],
    [0.432, 122.0],
    [0.49, 94.0],
    [0.606, 110.0],
    [0.73, 45.0],
    [0.8, 61.0],
    [0.895, 129.0],
    [0.934, 121.0],
    [1.0, 158.0],
];
const FAR: [[f64; 2]; 12] = [
    [0.0, 114.0],
    [0.082, 134.0],
    [0.146, 90.0],
    [0.268, 64.0],
    [0.36, 88.0],
    [0.46, 74.0],
    [0.51, 84.0],
    [0.63, 52.0],
    [0.743, 31.0],
    [0.82, 61.0],
    [0.92, 84.0],
    [1.0, 126.0],
];
const NEAR: [[f64; 2]; 11] = [
    [0.0, 118.0],
    [0.185, 69.0],
    [0.243, 74.0],
    [0.381, 41.0],
    [0.474, 55.0],
    [0.616, 24.0],
    [0.687, 22.0],
    [0.74, 9.0],
    [0.858, 52.0],
    [0.908, 59.0],
    [1.0, 84.0],
];
const NEAREST: [[f64; 2]; 9] = [
    [0.0, 69.0],
    [0.11, 43.0],
    [0.222, 32.0],
    [0.41, 16.0],
    [0.58, 0.0],
    [0.698, 0.0],
    [0.808, 18.0],
    [0.936, 50.0],
    [1.0, 57.0],
];
/// Where the firs of the shore are, and how tall.
const FIRS: [[f64; 2]; 10] = [
    [0.009, 183.0],
    [0.048, 95.0],
    [0.073, 136.0],
    [0.108, 85.0],
    [0.155, 58.0],
    [0.18, 68.0],
    [0.87, 55.0],
    [0.915, 96.0],
    [0.956, 132.0],
    [0.99, 169.0],
];

impl Place {
    fn tone(&self, much: f64) -> Rgb {
        mix(self.page.paper, self.cold, much)
    }

    pub fn stone(&self, much: f64) -> Rgb {
        let Page { paper, ink, accent, dark, .. } = self.page;
        if dark { self.tone(much) } else { mix(paper, mix(ink, accent, 0.37), 0.86 - 1.42 * much) }
    }

    /// What is dark before the light.
    fn shadow(&self) -> Rgb {
        let Page { paper, ink, accent, dark, .. } = self.page;
        if dark { paper } else { mix(ink, accent, 0.24) }
    }
}

pub fn bank(place: &Place, chance: &mut Chance) -> Sheet {
    let Place { page: Page { w, paper, ink, phone, .. }, shore, house, .. } = *place;
    sheet(w, shore, |pen| {
        sky(pen, chance, place);
        for (points, light, broken, trees, crags) in [
            (&FARTHEST[..], 0.405, 0.97, 0.0, true),
            (&FAR, 0.284, 0.88, 0.15, true),
            (&NEAR, 0.175, 0.55, 0.44, false),
            (&NEAREST, 0.082, 0.36, 0.78, false),
        ] {
            rock(pen, chance, place, points, &Rock { light, broken, trees, crags });
        }
        cabin(pen, place);
        let [x, over] = [house[0] / w, shore - house[1]];
        let shore_line = [
            [0.0, 42.0],
            [0.096, 23.0],
            [x - 0.055, over + 1.0],
            [x + 0.045, over - 1.0],
            [x + 0.083, 6.0],
            [0.51, 0.0],
            [0.75, 0.0],
            [0.866, 3.0],
            [0.952, 12.0],
            [1.0, 28.0],
        ];
        rock(pen, chance, place, &shore_line, &Rock { light: 0.018, broken: 0.12, trees: 0.0, crags: false });
        let a = if phone { 0.49 } else { 1.0 };
        for [u, long] in FIRS {
            fir(pen, chance, [w * u, shore - 3.0], long * a, place.shadow());
            fir(pen, chance, [w * u - 12.0, shore - 3.0], long * 0.57 * a, place.shadow());
        }
        for _ in 0..110 {
            let [x, y, wide, alpha] = std::array::from_fn(|_| chance.next());
            let ink = paint(place.tone(0.28), alpha * 0.5);
            pen.rect(&ink, x * w, shore - 1.0 - y * 2.0, 4.0 + wide * 24.0, 1.0);
        }
        pen.grain([w, shore], [ink, paper], 321, 0.038);
    })
}

fn sky(pen: &mut Pen, chance: &mut Chance, place: &Place) {
    let Place { page, shore, sun: [x, y], sun_radius: radius, .. } = *place;
    let Page { w, paper, ink, accent, dark, phone, .. } = page;
    let stops = [
        (0.0, place.tone(0.1), 1.0),
        (0.31, paper, 1.0),
        (0.7, paper, 1.0),
        (0.81, place.tone(0.075), 1.0),
        (0.96, mix(paper, accent, 0.53), 1.0),
        (1.0, place.tone(0.83), 1.0),
    ];
    pen.rect(&linear([0.0, 0.0], [0.0, shore], &stops), 0.0, 0.0, w, shore);
    pen.cloud(w * 0.17, 0.0, [w * 0.5, 195.0], accent, 0.09);
    pen.cloud(x, y, [radius * 5.0, radius * 2.7], accent, 0.23);
    for _ in 0..if phone { 85 } else { 180 } {
        let [x, y, radius, alpha] = std::array::from_fn(|_| chance.next());
        let y = y.powf(1.5) * 205.0;
        pen.disk(x * w, y, 0.3 + radius * 0.72, ink, alpha * 0.34 * (1.0 - y / 280.0));
    }
    pen.disk(x, y, radius, accent, 0.94);
    pen.disk(x, y, radius, ink, if dark { 0.12 } else { 0.04 });
    pen.bow(x, y, radius * 1.12, -2.74, -0.45);
    pen.line(&paint(accent, 0.24), 0.85);
    for _ in 0..20 {
        let [up, left, wide, tall, alpha] = std::array::from_fn(|_| chance.next());
        let left = x - radius * 1.45 + left * radius * 2.85;
        let up = y + (up - 0.23) * radius * 1.2;
        pen.rect(&paint(paper, alpha * 0.19), left, up, radius * (0.1 + wide), 0.6 + tall * 1.25);
    }
}

fn cabin(pen: &mut Pen, place: &Place) {
    let Page { accent, phone, .. } = place.page;
    pen.save_at(place.house[0], place.house[1], 0.0, 1.0, 1.0);
    if phone {
        pen.scale(0.69, 0.69);
    }
    let shape = |pen: &mut Pen, points: &[[f64; 2]], ink: Rgb| {
        pen.lines(points);
        pen.close();
        pen.fill(&paint(ink, 1.0));
    };
    let rect = |pen: &mut Pen, [x, y, wide, tall]: [f64; 4], ink: Rgb, alpha: f64| {
        pen.rect(&paint(ink, alpha), x, y, wide, tall);
    };
    let shadow = place.shadow();
    rect(pen, [-37.0, -22.0, 65.0, 25.0], place.stone(0.045), 1.0);
    rect(pen, [-9.0, -42.0, 6.0, 17.0], shadow, 1.0);
    shape(pen, &[[-43.0, -19.0], [-21.0, -38.0], [16.0, -38.0], [36.0, -19.0]], shadow);
    shape(pen, &[[-41.0, -20.0], [-21.0, -38.0], [16.0, -38.0], [-1.0, -20.0]], place.stone(0.112));
    let gable = [[-5.0, -20.0], [16.0, -39.0], [36.0, -20.0], [32.0, -20.0], [16.0, -34.0], [0.0, -20.0]];
    shape(pen, &gable, place.stone(0.21));
    rect(pen, [-20.0, -38.0, 37.0, 1.3], accent, 0.58);
    for x in [-32.0, -25.0, -14.0, -7.0, 7.0, 15.0, 23.0] {
        rect(pen, [x, -16.0, 4.4, 9.0], place.window, 0.98);
        rect(pen, [x, -12.0, 4.4, 1.0], shadow, 0.4);
    }
    rect(pen, [14.0, -26.0, 4.0, 5.0], accent, 0.69);
    rect(pen, [-39.0, 0.0, 72.0, 5.0], shadow, 1.0);
    count(6).for_each(|nth| rect(pen, [-36.0 + nth * 13.0, 3.0, 2.0, 16.0], shadow, 1.0));
    pen.cloud(7.0, -10.0, [62.0, 27.0], accent, 0.19);
    pen.restore();
}
