//! The face of a robot, as `RobotFace.svelte` draws it: a square of 64 cut to a disc. A head says where its eyes, its
//! mouth and its crown are, and every other part fits every head.

mod features;
mod tops;

use crate::{
    robots::{Family, Robot},
    theme::{ROBOTS, robot as ink},
};
use egui::{Color32, ColorImage};
use vello_cpu::{
    Pixmap, RenderContext, RenderSettings, Resources,
    color::{AlphaColor, Srgb},
    kurbo::{Affine, BezPath, Cap, Circle, Ellipse, Join, RoundedRect, Shape, Stroke},
};

/// A place, or how far a shape reaches across and down.
type Pair = (f64, f64);

/// How finely a curve is drawn, in parts of a square of 64.
const FINE: f64 = 0.02;

/// What a face shows of how its robot is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mood {
    Awake,
    Asleep,
    Dizzy,
}

/// Where the parts sit on a head, whose middle is at 32.
struct Rig {
    eyes: f64,
    /// How far each eye is from the middle.
    apart: f64,
    /// The size of the eyes and of the mouth.
    scale: f64,
    mouth: f64,
    /// The top of the head, and where the brim of a hat sits.
    crown: f64,
    brow: f64,
    /// Half the width of the head, at the height of its sides.
    half: f64,
    side: f64,
    cheeks: f64,
    cheek: f64,
}

struct Brush {
    canvas: RenderContext,
    at: Affine,
    base: Color32,
    soft: Color32,
    deep: Color32,
    /// What the eyes and the mouth are drawn with, and what shines in them.
    ink: Color32,
    light: Color32,
    /// On a screen, the parts light up.
    lit: bool,
}

/// The outline of a head, its top, where its crown is, half its width, and where it shines.
const JELLY: [(&str, f64, f64, f64, Pair); 6] = [
    ("M7 46C6 29 18 15 32 15C47 15 58 29 57 46C56 58 45 62 32 62C19 62 8 58 7 46Z", 16.0, 15.0, 23.0, (20.0, 26.0)),
    ("M32 8C38 16 56 28 56 46C56 58 45 63 32 63C19 63 8 58 8 46C8 28 26 16 32 8Z", 12.0, 9.0, 19.0, (25.0, 25.0)),
    ("M3 50C3 36 16 25 32 25C48 25 61 36 61 50C61 59 49 63 32 63C15 63 3 59 3 50Z", 25.0, 25.0, 27.0, (16.0, 35.0)),
    (
        "M7 48C6 34 10 17 21 17C27 17 29 22 32 22C35 22 37 17 43 17C54 17 58 34 57 48C56 59 45 63 32 63C19 63 8 59 7 48Z",
        16.0,
        22.0,
        23.0,
        (18.0, 27.0),
    ),
    ("M32 10C43 10 50 24 51 38C52 53 44 62 32 62C20 62 12 53 13 38C14 24 21 10 32 10Z", 12.0, 10.0, 17.0, (22.0, 22.0)),
    (
        "M6 47C5 37 10 30 17 29C17 21 24 16 32 16C40 16 47 21 47 29C54 30 59 37 58 47C57 58 46 62 32 62C18 62 7 58 6 47Z",
        17.0,
        16.0,
        24.0,
        (22.0, 24.0),
    ),
];

/// The outline of a head, its crown, its eyes and half its width.
const BUBBLE: [(&str, f64, f64, f64); 6] = [
    ("M7 42A25 25 0 1 1 57 42A25 25 0 1 1 7 42Z", 17.0, 41.0, 24.0),
    ("M32 13C46 24 57 34 57 47C57 61 45 72 32 72C19 72 7 61 7 47C7 34 18 24 32 13Z", 13.0, 42.0, 23.0),
    ("M13 34A19 19 0 0 1 51 34L51 72L13 72Z", 15.0, 41.0, 19.0),
    ("M9 35A17 17 0 0 1 26 18L38 18A17 17 0 0 1 55 35L55 74L9 74Z", 18.0, 41.0, 23.0),
    ("M4 50C4 30 16 21 32 21C48 21 60 30 60 50L60 72L4 72Z", 21.0, 42.0, 27.0),
    (
        "M11 38C11 23 20 15 32 15C44 15 53 23 53 38L53 57Q48.5 53 44 57Q39.5 61 35 57Q32 54 29 57Q24.5 61 20 57Q15.5 53 11 57Z",
        15.0,
        35.0,
        21.0,
    ),
];

/// The same, and the height of its sides.
const CAPSULE: [(&str, f64, f64, f64, f64); 6] = [
    ("M6 36A26 26 0 1 1 58 36A26 26 0 1 1 6 36Z", 10.0, 33.0, 26.0, 36.0),
    ("M9 37A23 27 0 1 1 55 37A23 27 0 1 1 9 37Z", 10.0, 33.0, 23.0, 37.0),
    (
        "M7 30A18 18 0 0 1 25 12L39 12A18 18 0 0 1 57 30L57 44A18 18 0 0 1 39 62L25 62A18 18 0 0 1 7 44Z",
        12.0,
        33.0,
        25.0,
        37.0,
    ),
    ("M10 34C10 14 54 12 56 32C58 50 48 62 32 62C16 62 10 52 10 34Z", 14.0, 33.0, 23.0, 36.0),
    (
        "M32 9Q34 9 36 10L53 20Q56 22 56 25L56 45Q56 48 53 50L36 60Q32 62 28 60L11 50Q8 48 8 45L8 25Q8 22 11 20L28 10Q30 9 32 9Z",
        9.0,
        34.0,
        24.0,
        35.0,
    ),
    ("M4 38A28 22 0 1 1 60 38A28 22 0 1 1 4 38Z", 16.0, 36.0, 28.0, 38.0),
];

/// The left, the top, the width, the height and the corners of a head that is a box.
const RETRO: [[f64; 5]; 6] = [
    [11.0, 16.0, 42.0, 36.0, 11.0],
    [10.0, 13.0, 44.0, 42.0, 21.0],
    [14.0, 12.0, 36.0, 42.0, 11.0],
    [7.0, 19.0, 50.0, 32.0, 11.0],
    [12.0, 14.0, 40.0, 40.0, 5.0],
    [5.0, 20.0, 54.0, 30.0, 15.0],
];

/// The left, the top, the width and the height of the screen of such a head.
const fn screen([x, y, w, h, _]: [f64; 5]) -> [f64; 4] {
    [x + 5.0, y + 6.0, w - 10.0, (h - 15.0).min(22.0)]
}

/// Its colour, before anything else says how it is.
pub fn color(robot: Robot) -> Color32 {
    ROBOTS[robot.color as usize % ROBOTS.len()]
}

/// The face, so many pixels wide, in its colours or in greys.
pub fn draw(robot: Robot, mood: Mood, side: u16, lit: bool) -> ColorImage {
    let base = color(robot);
    let screened = robot.family == Family::Retro;
    let alone = RenderSettings { num_threads: 0, ..Default::default() };
    let mut brush = Brush {
        canvas: RenderContext::new_with(side, side, alone),
        at: Affine::scale(f64::from(side) / 64.0),
        base,
        soft: base.lerp_to_gamma(ink::SHINE, 0.7),
        deep: base.lerp_to_gamma(ink::INK, 0.28),
        ink: if screened { ink::LED } else { ink::INK },
        light: if screened { ink::SCREEN } else { ink::SHINE },
        lit: screened,
    };
    brush.canvas.set_transform(brush.at);
    brush.canvas.push_clip_layer(&Circle::new((32.0, 32.0), 32.0).to_path(FINE));
    let ground = if robot.family == Family::Capsule { brush.base } else { brush.soft };
    brush.fill(ground, &Circle::new((32.0, 32.0), 33.0));
    let tilt = if robot.family == Family::Capsule {
        Affine::rotate_about((-11.0_f64).to_radians(), (32.0, 36.0)) * Affine::translate((3.0, 6.0))
    } else {
        Affine::IDENTITY
    };
    brush.within(tilt, |brush| {
        let rig = Rig::of(robot);
        brush.top(robot, &rig, false);
        brush.head(robot);
        brush.features(robot, &rig, mood);
        brush.top(robot, &rig, true);
    });
    if mood == Mood::Asleep {
        let snore = ink::INK.gamma_multiply(0.55);
        brush.line(snore, 1.8, "M41 15h4.6l-4.6 5h4.6M47.5 8h3.4l-3.4 3.8h3.4");
    }
    brush.canvas.pop_layer();
    brush.done(side, lit)
}

impl Rig {
    fn of(robot: Robot) -> Self {
        let shape = robot.shape as usize % 6;
        match robot.family {
            Family::Jelly => {
                let (_, head, crown, half, _) = JELLY[shape];
                let eyes = head + 15.0;
                Self { mouth: eyes + 9.0, cheeks: eyes + 9.0, ..Self::soft(eyes, 6.0, 1.0, (head, crown), half) }
            }
            Family::Bubble => {
                let (_, crown, eyes, half) = BUBBLE[shape];
                let rig = Self::soft(eyes, 7.5, 0.9, (crown, crown), half);
                Self { side: eyes, cheek: (half - 4.0).min(15.0), ..rig }
            }
            Family::Capsule => {
                let (_, crown, eyes, half, side) = CAPSULE[shape];
                let rig = Self::soft(eyes, 8.0, 1.0, (crown, crown), half);
                Self { mouth: eyes + 8.5, side, cheeks: eyes + 9.0, cheek: (half - 6.0).min(16.0), ..rig }
            }
            Family::Retro => Self::boxed(RETRO[shape], robot.mouth != 0),
        }
    }

    /// That of a head without a screen.
    fn soft(eyes: f64, apart: f64, scale: f64, (head, crown): (f64, f64), half: f64) -> Self {
        Self {
            eyes,
            apart,
            scale,
            mouth: eyes + 7.0,
            crown,
            brow: (head + 3.0).max(eyes - 14.0),
            half,
            side: eyes + 2.0,
            cheeks: eyes + 7.0,
            cheek: (half - 3.0).min(17.0),
        }
    }

    /// A screen that has a mouth to show has its eyes higher.
    fn boxed(head: [f64; 5], talks: bool) -> Self {
        let [_, top, wide, tall, _] = head;
        let [_, y, w, h] = screen(head);
        Self {
            eyes: y + h * if talks { 0.38 } else { 0.5 },
            apart: w / 4.2,
            scale: (h / 22.0 * 0.8).min(0.8),
            mouth: y + h * 0.62,
            crown: top,
            brow: top - 1.0,
            half: wide / 2.0,
            side: top + tall / 2.0,
            cheeks: y + h * 0.66,
            cheek: w / 2.0 - 4.5,
        }
    }
}

impl Brush {
    fn within(&mut self, by: Affine, draw: impl FnOnce(&mut Self)) {
        let before = self.at;
        self.at = before * by;
        self.canvas.set_transform(self.at);
        draw(self);
        self.at = before;
        self.canvas.set_transform(before);
    }

    fn ink(&mut self, colour: Color32) {
        let [red, green, blue, alpha] = colour.to_srgba_unmultiplied();
        self.canvas.set_paint(AlphaColor::<Srgb>::from_rgba8(red, green, blue, alpha));
    }

    fn fill(&mut self, colour: Color32, shape: &impl Shape) {
        self.ink(colour);
        self.canvas.fill_path(&shape.to_path(FINE));
    }

    fn stroke(&mut self, colour: Color32, wide: f64, shape: &impl Shape) {
        self.ink(colour);
        self.canvas.set_stroke(Stroke::new(wide).with_caps(Cap::Round).with_join(Join::Round));
        self.canvas.stroke_path(&shape.to_path(FINE));
    }

    /// Fills what an SVG path is around.
    fn path(&mut self, colour: Color32, path: &str) {
        self.fill(colour, &outline(path));
    }

    /// Draws along an SVG path.
    fn line(&mut self, colour: Color32, wide: f64, path: &str) {
        self.stroke(colour, wide, &outline(path));
    }

    fn oval(&mut self, colour: Color32, (x, y): Pair, (wide, tall): Pair) {
        self.fill(colour, &Ellipse::new((x, y), (wide, tall), 0.0));
    }

    fn dot(&mut self, colour: Color32, at: Pair, round: f64) {
        self.fill(colour, &Circle::new(at, round));
    }

    fn tile(&mut self, colour: Color32, [x, y, w, h]: [f64; 4], corners: f64) {
        self.fill(colour, &RoundedRect::new(x, y, x + w, y + h, corners));
    }

    fn head(&mut self, robot: Robot) {
        let (shape, shine) = (robot.shape as usize % 6, ink::SHINE.gamma_multiply(0.3));
        match robot.family {
            Family::Jelly => {
                let (head, .., at) = JELLY[shape];
                for foot in [22.0, 42.0] {
                    self.oval(self.deep, (foot, 62.0), (6.0, 3.0));
                }
                self.path(self.base, head);
                let gloss = ink::SHINE.gamma_multiply(0.45);
                self.fill(gloss, &Ellipse::new(at, (6.0, 3.5), (-25.0_f64).to_radians()));
            }
            Family::Bubble => {
                let (head, crown, ..) = BUBBLE[shape];
                self.path(self.base, head);
                self.fill(shine, &Ellipse::new((22.0, crown + 11.0), (7.0, 4.5), (-30.0_f64).to_radians()));
            }
            Family::Capsule => self.path(ink::FACE, CAPSULE[shape].0),
            Family::Retro => self.boxed(RETRO[shape], shine),
        }
    }

    fn boxed(&mut self, head: [f64; 5], shine: Color32) {
        let [x, y, w, h, corners] = head;
        let [_, top, _, tall] = screen(head);
        self.tile(self.deep, [20.0, y + h - 2.0, 24.0, 30.0], 7.0);
        for ear in [x - 5.0, x + w - 2.0] {
            self.tile(self.deep, [ear, y + h / 2.0 - 6.0, 7.0, 12.0], 3.0);
        }
        self.tile(self.base, [x, y, w, h], corners);
        self.tile(ink::SCREEN, screen(head), 6.0);
        if h - (top - y) - tall > 8.0 {
            self.line(self.deep, 2.0, &format!("M27 {}h10", top + tall + 4.5));
        }
        self.oval(shine, (x + 9.0, y + 4.0), (5.0, 2.0));
    }

    fn done(mut self, side: u16, lit: bool) -> ColorImage {
        let mut drawn = Pixmap::new(side, side);
        self.canvas.flush();
        self.canvas.render(&mut drawn, &mut Resources::new());
        let (pixels, _) = drawn.data_as_u8_slice().as_chunks();
        let pixel = |[red, green, blue, alpha]: &[u8; 4]| {
            let color = Color32::from_rgba_premultiplied(*red, *green, *blue, *alpha);
            if lit { color } else { grey(color) }
        };
        let pixels = pixels.iter().map(pixel).collect();
        ColorImage::new([side.into(), side.into()], pixels)
    }
}

/// What `--avatar-rest` of `tokens.css` makes of a colour: without its hue, a little darker and a little flatter.
pub fn grey(color: Color32) -> Color32 {
    let [red, green, blue, alpha] = color.to_array().map(f32::from);
    let light = (0.2126 * red + 0.7152 * green + 0.0722 * blue) * 0.92;
    let light = (light * 0.95 + alpha * 0.025).round() as u8;
    Color32::from_rgba_premultiplied(light, light, light, color.a())
}

fn outline(path: &str) -> BezPath {
    BezPath::from_svg(path).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_shows_on_every_head() {
        let mut plain =
            Robot { family: Family::Jelly, shape: 0, color: 0, eyes: 0, mouth: 0, top: 0, cheeks: 0, gear: 0 };
        for family in [Family::Jelly, Family::Bubble, Family::Capsule, Family::Retro] {
            plain.family = family;
            let without = draw(plain, Mood::Awake, 40, true);
            let differs = |other: Robot| {
                let with = draw(other, Mood::Awake, 40, true);
                assert!(with.pixels() != without.pixels(), "{other:?}");
            };
            (1..6).for_each(|shape| differs(Robot { shape, ..plain }));
            (1..18).for_each(|color| differs(Robot { color, ..plain }));
            (1..16).for_each(|eyes| differs(Robot { eyes, ..plain }));
            (1..12).for_each(|mouth| differs(Robot { mouth, ..plain }));
            (1..18).for_each(|top| differs(Robot { top, ..plain }));
            (1..4).for_each(|cheeks| differs(Robot { cheeks, ..plain }));
            (1..5).for_each(|gear| differs(Robot { gear, ..plain }));
        }
    }

    #[test]
    fn a_face_is_a_disc_that_is_grey_at_rest() {
        let robot = Robot::drawn("anyone");
        let [lit, grey] = [true, false].map(|lit| draw(robot, Mood::Awake, 40, lit));
        assert_eq!(lit.pixels()[0], Color32::TRANSPARENT);
        assert!(grey.pixels().iter().all(|pixel| pixel.r() == pixel.g() && pixel.g() == pixel.b()));
        assert!(lit.pixels().iter().any(|pixel| pixel.r() != pixel.b()));
    }
}
