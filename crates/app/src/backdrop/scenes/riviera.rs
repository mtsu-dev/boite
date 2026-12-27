//! A road by the sea as the sun sets, driven without end. The pointer turns the wheel, and a press goes faster.

mod bay;
mod bridge;
mod road;
mod sky;

use crate::backdrop::{
    Input, Page, Scene,
    hue::{Chance, linear},
    pen::{Pen, Sheet, sheet},
    sums::{cos, count, sin, smooth, square},
};
use bay::{Bay, PAD, bar, falls, glow, poly};
use bridge::Bridge;
use road::{Eye, Road};
use std::{f64::consts::PI, sync::Arc};
use vello_cpu::Pixmap;

/// It is drawn smaller than the page, and its dots can be seen.
struct Stage {
    pen: Pen,
    picture: Sheet,
}

impl Stage {
    fn new(page: &Page) -> Self {
        let size = if page.phone { 0.91 } else { 0.79 };
        let [wide, tall] = [page.w, page.h].map(|side| (side * size).round() as u16);
        Self { pen: Pen::new(wide, tall), picture: Sheet(Arc::new(Pixmap::new(wide, tall))) }
    }
}

pub struct Riviera {
    of: Bay,
    sky: Sheet,
    bridge: Bridge,
    road: Road,
    veil: Sheet,
    grain: Sheet,
    stage: Option<Stage>,
}

pub fn new(page: &Page) -> Box<dyn Scene> {
    let (of, mut chance) = (Bay::new(page), Chance(36512));
    let flare = of.flare();
    let sky = sky::sky(of, &mut chance);
    let bridge = bridge::bridge(of, &flare, &mut chance);
    let grain = grain(&of, &mut chance);
    let road = Road::new(of, flare, &mut chance);
    Box::new(Riviera { of, sky, bridge, road, veil: veil(&of), grain, stage: None })
}

fn grain(of: &Bay, chance: &mut Chance) -> Sheet {
    const SIZE: [usize; 2] = [151, 153];
    let mut dots = Vec::with_capacity(SIZE[0] * SIZE[1] * 4);
    for (y, x) in (0..SIZE[1]).flat_map(|y| (0..SIZE[0]).map(move |x| (y, x))) {
        let much = (chance.next() - 0.5) * 1.14 + if (x ^ y) & 1 == 1 { 0.24 } else { -0.24 };
        dots.extend(if much > 0.0 { of.white } else { of.night });
        dots.push((15.0 * much.abs()).round() as u8);
    }
    Sheet::of(SIZE[0], SIZE[1], dots)
}

/// Leaves the words quiet.
fn veil(of: &Bay) -> Sheet {
    let Page { w, h, paper, dark, phone, .. } = of.page;
    sheet(w, h, |pen| {
        let (y, size) = if phone { (302.0, [w * 0.7, 156.0]) } else { (301.0, [w * 0.412, 207.0]) };
        let stops =
            [(0.0, paper, 0.99), (0.51, paper, 0.96), (0.67, paper, 0.78), (0.91, paper, 0.16), (1.0, paper, 0.0)];
        pen.wash([w * 0.5, y], size, 0.0, 0.0, &stops);
        let edges = [
            (0.0, of.night, if dark { 0.21 } else { 0.06 }),
            (0.16, of.night, 0.0),
            (0.85, of.night, 0.0),
            (1.0, of.night, 0.26),
        ];
        pen.rect(&falls(0.0, h, &edges), 0.0, 0.0, w, h);
    })
}

impl Scene for Riviera {
    fn draw(&mut self, pen: &mut Pen, t: f64, p: &Input) {
        let Page { w, h, phone, .. } = self.of.page;
        let (steer, pitch) = (p.dx * p.power, p.dy * p.power);
        let (mut distance, mut burst) = (t * 5.7, 0.0);
        for tap in &p.taps {
            // As long as what repeats on the road: nothing jumps once a press is over.
            let u = (tap.age / 2.1).clamp(0.0, 1.0);
            distance += 24.0 * smooth(u);
            burst += square(sin(PI * u.powf(0.66)));
        }
        let burst = burst.min(1.0);
        let (zoom, sway) = (1.0 - 0.118 * burst, sin(t * 0.264));
        let eye = Eye {
            distance,
            burst,
            zoom,
            drift: if phone { -0.57 } else { -0.45 } - 0.427 * steer + 0.08 * sin(0.49 * t),
            bend: w * if phone { 0.405 } else { 0.346 } * zoom * (1.0 + 0.064 * sway),
            vanishing: w * (0.27 + 0.031 * steer + 0.019 * sin(t * 0.169) + 0.036 * burst),
        };
        let lean = if phone { 0.046 } else { 0.035 } * steer + 0.007 * sin(0.28 * t) - 0.008;
        let up = pitch * if phone { 10.0 } else { 17.0 } + 1.55 * sin(t * 0.91) - burst * 4.0;
        let Stage { pen: mut on, mut picture } = self.stage.take().unwrap_or_else(|| Stage::new(&self.of.page));
        on.scale(picture.wide() / w, picture.tall() / h);
        on.save_at(w / 2.0, self.of.end + up, lean, 1.0, 1.0);
        on.shift(-w / 2.0, -self.of.end);
        self.far(&mut on, t, w * (0.011 * sway - 0.022 * steer), &eye);
        self.over(&mut on, t, w * (0.011 * sway - 0.031 * steer + 0.006 * sin(t * 0.24) + 0.021 * burst));
        self.near(&mut on, &eye);
        on.restore();
        on.put(&self.veil, 0.0, 0.0);
        on.rect(&self.grain.tiles(), 0.0, 0.0, w, h);
        on.finish(Arc::make_mut(&mut picture.0));
        pen.rough = true;
        pen.fit(&picture, 0.0, 0.0, w, h);
        pen.rough = false;
        self.stage = Some(Stage { pen: on, picture });
    }
}

impl Riviera {
    /// The sky, the sun on the water, and a plane.
    fn far(&self, pen: &mut Pen, t: f64, pan: f64, eye: &Eye) {
        let Bay { page: Page { w, phone, .. }, accent, fog, silver, sea, sun, radius, .. } = self.of;
        pen.put(&self.sky, pan - PAD, -PAD);
        for i in count(34) {
            let d = (i * 17.479) % 92.0;
            let x = sun[0] + pan + radius * sin(78.0 * i) + sin(t * 0.57 + i) * 5.0;
            let alpha = (0.26 + 0.26 * sin(t * 1.3 + i)) * (1.0 - d / 94.0);
            bar(pen, [x, sea + d, 3.0 + 0.107 * d, 0.9], silver, alpha);
        }
        let tail = if phone { 168.0 } else { 351.0 };
        let flight = (0.367 + t * 0.012) % 2.45;
        let (x, y) = (pan + w * (1.15 - flight), 84.0 + (flight - 0.367) * w * 91.0 / tail);
        let stops = [(0.0, silver, 0.51), (0.17, accent, 0.35), (0.7, fog, 0.15), (1.0, silver, 0.0)];
        let trail = linear([x, y], [x + tail, y - 91.0], &stops);
        for y in [y, y + 3.0] {
            poly(pen, &[[x, y], [x + tail, y - 93.0], [x + tail, y - 88.0], [x, y + 0.88]], &trail);
        }
        self.road.light(pen, [x, y], 12.0 + 6.0 * sin(t * 4.4).max(0.0).powi(14), 1.0);
        self.road.causeway(pen, eye);
    }

    /// The bridge, and what goes over it.
    fn over(&self, pen: &mut Pen, t: f64, x: f64) {
        let Bridge { sheet, deck, lamps } = &self.bridge;
        pen.put(sheet, x - PAD, -PAD);
        for i in count(7) {
            let u = (i * 0.417 + t * 0.039).fract();
            let at = (deck.end() + PAD) * u - PAD;
            let y = deck.at(at) - 6.0 * (1.0 - u * 0.77);
            self.road.light(pen, [at + x, y], 13.0 * (1.0 - u * 0.63), 0.92);
        }
        for [u, y, size] in lamps {
            self.road.light(pen, [u + x, *y], 43.0 * size, cos(t * 3.1).max(0.0).powi(6));
        }
    }

    fn near(&self, pen: &mut Pen, eye: &Eye) {
        let Bay { page: Page { phone, .. }, accent, end, .. } = self.of;
        let lamps = self.road.lamps(eye);
        self.road.asphalt(pen, eye, &lamps);
        lamps.iter().for_each(|lamp| self.road.pole(pen, eye, *lamp));
        self.road.barrier(pen, eye, -1.0);
        self.road.barrier(pen, eye, 1.0);
        let size = if phone { [89.0, 21.0] } else { [161.0, 34.0] };
        glow(pen, [eye.vanishing + 31.0, end - 1.0], size, accent, 0.5);
        self.road.light(pen, [eye.vanishing + 26.0, end], if phone { 15.0 } else { 24.0 }, 0.71);
    }
}
