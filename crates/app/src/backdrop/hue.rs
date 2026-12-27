//! The colours of a scene, all made of the three it is given, and the grain of its paper.

use super::{
    Page,
    pen::{Pen, Sheet},
};
use vello_cpu::{
    PaintType, PixelMetadata,
    color::{AlphaColor, Srgb},
    peniko::{Brush, ColorStop, Gradient, ImageAlphaType, InterpolationAlphaSpace},
};

pub type Rgb = [u8; 3];
pub type Paint = PaintType;

/// Colours that are not yet made darker by how much of them shows.
pub const PLAIN: PixelMetadata = PixelMetadata::new(ImageAlphaType::Alpha, true);
/// Colours that are.
pub const PREMIXED: PixelMetadata = PixelMetadata::new(ImageAlphaType::AlphaPremultiplied, true);

fn color([red, green, blue]: Rgb, alpha: f64) -> AlphaColor<Srgb> {
    AlphaColor::from_rgba8(red, green, blue, 255).with_alpha(alpha.clamp(0.0, 1.0) as f32)
}

pub fn paint(ink: Rgb, alpha: f64) -> Paint {
    Brush::Solid(color(ink, alpha))
}

pub fn mix(one: Rgb, other: Rgb, amount: f64) -> Rgb {
    let amount = amount.clamp(0.0, 1.0);
    std::array::from_fn(|nth| {
        (f64::from(one[nth]) + (f64::from(other[nth]) - f64::from(one[nth])) * amount).round() as u8
    })
}

fn shaded(mut gradient: Gradient, stops: &[(f64, Rgb, f64)]) -> Paint {
    gradient.interpolation_alpha_space = InterpolationAlphaSpace::Unpremultiplied;
    let mut last = 0.0;
    for (at, ink, alpha) in stops {
        // None is before the one that it follows.
        last = at.clamp(last, 1.0);
        gradient.stops.push(ColorStop { offset: last as f32, color: color(*ink, *alpha).into() });
    }
    Brush::Gradient(gradient)
}

pub fn linear(from: [f64; 2], to: [f64; 2], stops: &[(f64, Rgb, f64)]) -> Paint {
    shaded(Gradient::new_linear((from[0], from[1]), (to[0], to[1])), stops)
}

/// From one circle, of which these are the place and the radius, to another.
pub fn radial(from: [f64; 3], to: [f64; 3], stops: &[(f64, Rgb, f64)]) -> Paint {
    let [[x, y, inner], [to_x, to_y, outer]] = [from, to];
    shaded(Gradient::new_two_point_radial((x, y), inner as f32, (to_x, to_y), outer as f32), stops)
}

/// Keeps the same skyline, rocks and leaves whatever the size and the colours.
pub struct Chance(pub u32);

impl Chance {
    pub fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(self.0) / 4_294_967_296.0
    }

    pub fn within(&mut self, least: f64, most: f64) -> f64 {
        least + self.next() * (most - least)
    }
}

impl Pen {
    /// Covers a picture with a grain of the ink and the paper.
    pub fn grain(&mut self, [wide, tall]: [f64; 2], inks: [Rgb; 2], seed: u32, strength: f64) {
        const SIZE: [usize; 2] = [163, 173];
        let mut chance = Chance(seed);
        let mut dots = Vec::with_capacity(SIZE[0] * SIZE[1] * 4);
        for _ in 0..SIZE[0] * SIZE[1] {
            let nth = chance.next() - 0.5;
            dots.extend(inks[usize::from(nth <= 0.0)]);
            dots.push((nth.abs() * 510.0 * strength).round() as u8);
        }
        self.rect(&Sheet::of(SIZE[0], SIZE[1], dots).tiles(), 0.0, 0.0, wide, tall);
    }

    /// Calms what is behind the words.
    pub fn soften(&mut self, page: &Page) {
        let (at, size) = if page.phone { (328.0, [294.0, 212.0]) } else { (309.0, [520.0, 172.0]) };
        let stops = [(0.0, page.paper, 0.94), (0.48, page.paper, 0.82), (1.0, page.paper, 0.0)];
        self.wash([page.w * 0.5, at], size, 0.0, 0.18, &stops);
    }
}
