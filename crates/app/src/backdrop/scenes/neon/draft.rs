//! What the city is drawn with: squares of one size, on a page that is half as large as the scene.

use crate::backdrop::{
    Page,
    hue::{Chance, Rgb, linear, mix, paint},
    pen::{Pen, Sheet, sheet},
    sums::{count, square},
};

/// How much more is drawn on each side, for what moves with the pointer.
pub const PAD: f64 = 16.0;

/// The page in squares, the height of the railway, and the colours of the night.
#[derive(Clone, Copy)]
pub struct Night {
    pub page: Page,
    pub w: f64,
    pub h: f64,
    pub track: f64,
    pub night: Rgb,
    pub light: Rgb,
    pub lamp: Rgb,
    pub neon: Rgb,
    pub edge: Rgb,
    pub shadow: Rgb,
    pub seam: Rgb,
}

impl Night {
    pub fn new(page: &Page) -> Self {
        let Page { paper, ink, accent, dark, phone, .. } = *page;
        let night = if dark { paper } else { mix(ink, paper, 0.17) };
        let light = if dark { ink } else { paper };
        let steel = |k| steel(night, page, k);
        Self {
            page: *page,
            w: page.w / 2.0,
            h: page.h / 2.0,
            track: if phone { 289.0 } else { 340.0 },
            night,
            light,
            lamp: mix(accent, light, if dark { 0.53 } else { 0.84 }),
            neon: mix(accent, light, 0.17),
            edge: steel(0.34),
            shadow: steel(0.035),
            seam: steel(0.13),
        }
    }

    pub fn steel(&self, much: f64) -> Rgb {
        steel(self.night, &self.page, much)
    }

    /// The paper with some of the accent, as much by night as by day or not.
    pub fn base(&self, night: f64, day: f64) -> Rgb {
        mix(self.page.paper, self.page.accent, if self.page.dark { night } else { day })
    }
}

fn steel(night: Rgb, page: &Page, much: f64) -> Rgb {
    mix(night, page.accent, if page.dark { much } else { much * 0.89 })
}

/// Something at one distance: where it begins, how far it moves with the pointer, and the lights that blink on it.
pub struct Layer {
    pub sheet: Sheet,
    pub top: f64,
    pub depth: f64,
    pub lights: Vec<[f64; 3]>,
}

pub struct Draft<'a> {
    pub pen: &'a mut Pen,
    pub chance: &'a mut Chance,
    pub of: Night,
    pub lights: Vec<[f64; 3]>,
}

/// To the square that is nearest.
pub fn near(of: f64) -> f64 {
    (of + 0.5).floor()
}

pub fn layer(of: Night, chance: &mut Chance, top: f64, depth: f64, draw: impl FnOnce(&mut Draft)) -> Layer {
    let mut lights = Vec::new();
    let sheet = sheet(of.w + PAD * 2.0, of.h + PAD - top, |pen| {
        pen.shift(PAD, -top);
        let mut draft = Draft { pen, chance, of, lights: Vec::new() };
        draw(&mut draft);
        lights = draft.lights;
    });
    Layer { sheet, top, depth, lights }
}

impl Draft<'_> {
    pub fn some(&mut self) -> f64 {
        self.chance.next()
    }

    /// One of as many whole numbers.
    pub fn pick(&mut self, many: f64) -> f64 {
        (self.chance.next() * many).floor()
    }

    pub fn veil(&mut self, [x, y, wide, tall]: [f64; 4], ink: Rgb, alpha: f64) {
        self.pen.rect(&paint(ink, alpha), near(x), near(y), near(wide), near(tall));
    }

    pub fn rect(&mut self, place: [f64; 4], ink: Rgb) {
        self.veil(place, ink, 1.0);
    }

    pub fn line(&mut self, [x, y]: [f64; 2], [u, v]: [f64; 2], ink: Rgb, alpha: f64) {
        let many = (near(u) - near(x)).abs().max((near(v) - near(y)).abs()).max(1.0);
        for i in count(many as usize + 1) {
            self.veil([x + (u - x) * i / many, y + (v - y) * i / many, 1.0, 1.0], ink, alpha);
        }
    }

    pub fn glow(&mut self, x: f64, y: f64, size: [f64; 2], ink: Rgb, alpha: f64) {
        self.pen.wash([x, y], size, 0.0, 0.0, &[(0.0, ink, alpha), (0.36, ink, alpha * 0.48), (1.0, ink, 0.0)]);
    }

    /// Fades from the top of a place to its foot.
    pub fn band(&mut self, [x, y, wide, tall]: [f64; 4], stops: &[(f64, Rgb, f64)]) {
        self.pen.rect(&linear([0.0, y], [0.0, y + tall], stops), x, y, wide, tall);
    }

    pub fn disc(&mut self, x: f64, y: f64, radius: f64, ink: Rgb) {
        for i in count(2 * radius as usize + 1).map(|i| i - radius) {
            let half = (square(radius) - i * i).sqrt().floor();
            self.rect([x - half, y + i, half * 2.0 + 1.0, 1.0], ink);
        }
    }

    /// A small drawing: a number for each row, whose first bit is on the left.
    pub fn marks(&mut self, [x, y]: [f64; 2], wide: u32, rows: &[u32], ink: Rgb, size: f64) {
        for (j, row) in count(rows.len()).zip(rows) {
            for i in (0..wide).filter(|i| row & (1 << (wide - 1 - i)) != 0) {
                self.rect([x + f64::from(i) * size, y + j * size, size, size], ink);
            }
        }
    }

    /// A light that blinks.
    pub fn beacon(&mut self, x: f64, y: f64) {
        let phase = self.some() * 6.0;
        self.lights.push([x, y, phase]);
        self.veil([x, y, 1.0, 1.0], self.of.neon, 0.8);
    }

    pub fn aerial(&mut self, x: f64, y: f64, tall: f64, ink: Rgb, lit: bool) {
        let accent = self.of.page.accent;
        let tip = if self.of.page.dark { mix(ink, accent, 0.19) } else { ink };
        let foot = (tall * 0.35).floor();
        self.rect([x, y - tall, 1.0, tall], tip);
        self.rect([x - 1.0, y - foot, 3.0, foot], ink);
        if tall > 17.0 {
            self.rect([x - 2.0, y - tall + 7.0, 5.0, 1.0], tip);
            self.rect([x - 1.0, y - tall + 4.0, 3.0, 1.0], tip);
            self.veil([x - 1.0, y - foot, 2.0, 1.0], accent, 0.64);
        }
        if lit {
            self.beacon(x, y - tall);
        }
    }

    /// Rows of windows that far from each other, of which some are lit.
    pub fn windows(&mut self, [x, y, wide, tall]: [f64; 4], [dx, dy]: [f64; 2], often: f64, shine: f64) {
        let Night { night, lamp, page: Page { accent, .. }, .. } = self.of;
        for j in count(((tall / dy).ceil()).max(0.0) as usize).map(|j| y + j * dy) {
            let run = self.some();
            let shine = if run < 0.2 { shine * 0.27 } else { shine };
            for i in count((((wide - dx + 2.0) / dx).ceil()).max(0.0) as usize).map(|i| x + i * dx) {
                let on = self.some() < often;
                if !on && run > 0.65 {
                    continue;
                }
                let place = [i, j, dx - 1.0, if dy > 4.0 { 2.0 } else { 1.0 }];
                if on {
                    let ink = if self.some() < 0.7 { accent } else { lamp };
                    let alpha = shine * (0.23 + 0.72 * self.some());
                    self.veil(place, ink, alpha);
                } else {
                    self.veil(place, night, 0.36);
                }
            }
        }
    }

    /// Hangs from one place to another, with something to hold it every so far.
    pub fn wire(&mut self, [x, y]: [f64; 2], [u, v]: [f64; 2], sag: f64, ink: Rgb, alpha: f64, clips: usize) {
        let (many, mut before) = (u - x, y);
        for nth in 0..=many as usize {
            let i = nth as f64;
            let t = i / many;
            let y = near(y + (v - y) * t + 4.0 * sag * t * (1.0 - t));
            self.veil([x + i, before.min(y), 1.0, (y - before).abs().max(1.0)], ink, alpha);
            if clips > 0 && (nth + 8).is_multiple_of(clips) {
                self.veil([x + i, y, 2.0, 3.0], ink, alpha);
            }
            before = y;
        }
    }
}
