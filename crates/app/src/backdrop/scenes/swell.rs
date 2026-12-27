//! Rows of moving soundings: a field of heights read from near to far, with a second bank overhead.

use crate::backdrop::{
    Input, Page, Scene,
    hue::{Rgb, mix, paint},
    pen::{Pen, Sheet, sheet},
    sums::{cos, count, exp, sin, some, square, wrap},
};

const ROWS: usize = 26;

pub struct Swell {
    page: Page,
    grit: Sheet,
    tones: Vec<Rgb>,
    columns: usize,
}

pub fn new(page: &Page) -> Box<dyn Scene> {
    let Page { w, h, paper, ink, accent, .. } = *page;
    Box::new(Swell {
        page: *page,
        grit: sheet(w, h, |pen| pen.grain([w, h], [ink, paper], 111, 0.015)),
        tones: count(ROWS).map(|row| mix(ink, accent, 0.37 + 0.6 * square(sin(0.42 * row)))).collect(),
        columns: if page.phone { 68 } else { 112 },
    })
}

impl Scene for Swell {
    fn draw(&mut self, pen: &mut Pen, t: f64, p: &Input) {
        pen.put(&self.grit, 0.0, 0.0);
        for top in [true, false] {
            for row in 0..ROWS {
                let depth = square(row as f64 / 25.0) * 0.53 + row as f64 / 25.0 * 0.47;
                let points = self.row(top, depth, t * 0.59, p);
                self.show(pen, row, depth, &points);
                if row % 5 == 1 {
                    self.light(pen, wrap(t * 0.076 + row as f64 * 0.32 + 0.36, 1.0), top, depth, &points);
                }
            }
        }
        pen.soften(&self.page);
    }
}

impl Swell {
    fn size(&self) -> f64 {
        if self.page.phone { 0.72 } else { 1.0 }
    }

    /// Where its points are.
    fn row(&self, top: bool, depth: f64, phase: f64, p: &Input) -> Vec<[f64; 2]> {
        let Page { w, h, phone, .. } = self.page;
        let (sign, start) = match (top, phone) {
            (true, true) => (1.0, 119.0),
            (true, false) => (1.0, 145.0),
            (false, true) => (-1.0, 501.0),
            (false, false) => (-1.0, 633.0),
        };
        let baseline = start - sign * depth * if phone { 179.0 } else { 224.0 };
        let response = some((if top { 1.0 - p.y / h } else { p.y / h }) * 2.0 - 0.54);
        let point = |i: f64| {
            let u = (i / self.columns as f64 - 0.5) * (1.0 + 0.44 * depth) + 0.5;
            let x = u * w;
            let (z, k) = (depth * 4.6 - 0.42 * phase, if top { u } else { 1.0 - u });
            let relief = sin(k * 7.4 + z + phase * 0.95) * 39.0
                + cos(k * 11.7 - z * 0.96 - 0.43 * phase) * 29.0
                + sin(k * 3.4 + phase - z) * 21.0;
            let (d, g) = ((x - p.x) / if phone { 72.0 } else { 120.0 }, (depth - 0.42) * 2.0);
            let bulge = 100.0 * p.power * response * exp(-d * d - g * g) * (0.8 + 0.24 * cos(phase * 3.0 - 5.0 * d));
            [x, baseline + sign * self.size() * (relief + bulge)]
        };
        count(self.columns + 1).map(point).collect()
    }

    fn show(&self, pen: &mut Pen, row: usize, depth: f64, points: &[[f64; 2]]) {
        let (tone, major) = (self.tones[row], row.is_multiple_of(6));
        pen.lines(points);
        let alpha = (0.085 + 0.28 * depth) * if major { 1.71 } else { 0.72 };
        pen.line(&paint(tone, alpha), if major { 1.1 } else { 0.76 });
        let size = (0.92 + 1.79 * depth) * if major { 1.22 } else { 1.0 } * self.size();
        pen.begin();
        for [x, y] in points.iter().filter(|[x, _]| (-4.0..=self.page.w + 4.0).contains(x)) {
            pen.from(x + size, *y);
            pen.arc(*x, *y, size, 0.0, std::f64::consts::TAU);
        }
        pen.fill(&paint(tone, 0.32 + 0.44 * depth));
    }

    /// A light that goes along some rows.
    fn light(&self, pen: &mut Pen, at: f64, top: bool, depth: f64, points: &[[f64; 2]]) {
        let at = (self.columns as f64 + 16.0) * if top { at } else { 1.0 - at } - 8.0;
        let size = (1.0 + 1.6 * depth) * self.size();
        for (nth, [x, y]) in points.iter().enumerate() {
            let bright = some(1.0 - (nth as f64 - at).abs() / 6.0);
            if bright > 0.0 {
                pen.disk(*x, *y, size * (1.0 + 0.7 * bright), self.page.accent, bright * 0.93);
            }
        }
    }
}
