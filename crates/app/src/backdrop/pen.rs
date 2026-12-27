//! What a scene is drawn with, in the way of a canvas: a path, a paint, and a place that turns and is put back. It runs
//! on the processor, with what already draws the letters.

use super::hue::{PLAIN, PREMIXED, Paint, Rgb, paint, radial};
use std::{f64::consts::TAU, sync::Arc};
use vello_cpu::{
    ImageSource, PixelMetadata, Pixmap, RenderContext, Resources,
    filter_effects::{EdgeMode, Filter, FilterPrimitive},
    kurbo::{Affine, Arc as Bow, BezPath, Cap, Join, Point, Rect, RoundedRect, Shape, Stroke, Vec2},
    peniko::{BlendMode, Brush, Extend, ImageBrush, ImageQuality, ImageSampler},
};

/// How far a curve may be from the lines that draw it.
const CLOSE: f64 = 0.05;

/// A picture that is drawn once and put down many times.
#[derive(Clone)]
pub struct Sheet(pub Arc<Pixmap>);

impl Sheet {
    pub fn wide(&self) -> f64 {
        f64::from(self.0.width())
    }

    pub fn tall(&self) -> f64 {
        f64::from(self.0.height())
    }

    /// One of pixels that are red, green, blue and how much of them shows.
    pub fn of(wide: usize, tall: usize, pixels: Vec<u8>) -> Self {
        Self::with(wide, tall, pixels, PLAIN)
    }

    pub fn with(wide: usize, tall: usize, pixels: Vec<u8>, how: PixelMetadata) -> Self {
        Self(Arc::new(Pixmap::from_parts(pixels, wide as u16, tall as u16, how)))
    }

    /// The same, each pixel of a column and a row made into another. Its colours are as dark as little of them shows.
    pub fn each(&self, mut to: impl FnMut(usize, usize, [u8; 4]) -> [u8; 4]) -> Self {
        let wide = usize::from(self.0.width());
        let pixels = self.0.data_as_u8_slice().as_chunks::<4>().0.iter().enumerate();
        let pixels = pixels.flat_map(|(nth, of)| to(nth % wide, nth / wide, *of)).collect();
        Self::with(wide, usize::from(self.0.height()), pixels, PREMIXED)
    }

    /// The paint that repeats it.
    pub fn tiles(&self) -> Paint {
        let sampler = ImageSampler::new().with_extend(Extend::Repeat);
        Brush::Image(ImageBrush { image: ImageSource::Pixmap(self.0.clone()), sampler })
    }
}

#[derive(Clone, Copy)]
struct Kept {
    at: Affine,
    alpha: f64,
    clips: usize,
}

pub struct Pen {
    ctx: RenderContext,
    resources: Resources,
    at: Affine,
    /// How much of all that is drawn shows.
    pub alpha: f64,
    /// Pictures that are put down larger keep their square dots.
    pub rough: bool,
    clips: usize,
    kept: Vec<Kept>,
    path: BezPath,
    /// Where the path began: its points are of that place.
    base: Affine,
    stroke: Stroke,
}

/// Draws a picture of this size.
pub fn sheet(wide: f64, tall: f64, draw: impl FnOnce(&mut Pen)) -> Sheet {
    let (wide, tall) = (wide.ceil().max(1.0) as u16, tall.ceil().max(1.0) as u16);
    let mut pen = Pen::new(wide, tall);
    draw(&mut pen);
    let mut picture = Pixmap::new(wide, tall);
    pen.finish(&mut picture);
    Sheet(Arc::new(picture))
}

impl Pen {
    pub fn new(wide: u16, tall: u16) -> Self {
        Self {
            ctx: RenderContext::new(wide, tall),
            resources: Resources::new(),
            at: Affine::IDENTITY,
            alpha: 1.0,
            rough: false,
            clips: 0,
            kept: Vec::new(),
            path: BezPath::new(),
            base: Affine::IDENTITY,
            stroke: Stroke { join: Join::Miter, miter_limit: 10.0, ..Stroke::new(1.0) }.with_caps(Cap::Butt),
        }
    }

    /// Puts what was drawn there, and is ready for the next.
    pub fn finish(&mut self, picture: &mut Pixmap) {
        while !self.kept.is_empty() {
            self.restore();
        }
        self.ctx.flush();
        self.ctx.render(picture.as_mut(), &mut self.resources);
        self.ctx.reset_and_resize(picture.width(), picture.height());
        (self.at, self.alpha, self.rough) = (Affine::IDENTITY, 1.0, false);
    }

    pub fn save(&mut self) {
        self.kept.push(Kept { at: self.at, alpha: self.alpha, clips: self.clips });
    }

    pub fn restore(&mut self) {
        let Some(kept) = self.kept.pop() else { return };
        for _ in kept.clips..self.clips {
            self.ctx.pop_clip();
        }
        (self.at, self.alpha, self.clips) = (kept.at, kept.alpha, kept.clips);
    }

    /// Goes there, turned and stretched, until the restore.
    pub fn save_at(&mut self, x: f64, y: f64, angle: f64, wide: f64, tall: f64) {
        self.save();
        self.shift(x, y);
        self.turn(angle);
        self.scale(wide, tall);
    }

    pub fn shift(&mut self, x: f64, y: f64) {
        self.at *= Affine::translate((x, y));
    }

    pub fn turn(&mut self, angle: f64) {
        self.at *= Affine::rotate(angle);
    }

    pub fn scale(&mut self, wide: f64, tall: f64) {
        self.at *= Affine::scale_non_uniform(wide, tall);
    }

    pub fn bend(&mut self, by: [f64; 6]) {
        self.at *= Affine::new(by);
    }

    /// The ends and the corners of the next lines are round, or not.
    pub fn round(&mut self, is_round: bool) {
        let (cap, join) = if is_round { (Cap::Round, Join::Round) } else { (Cap::Butt, Join::Miter) };
        self.stroke = Stroke { join, ..self.stroke.clone() }.with_caps(cap);
    }

    /// The next lines are of dashes of this length and as far apart, or whole.
    pub fn dash(&mut self, dash: Option<[f64; 2]>) {
        self.stroke.dash_pattern = dash.into_iter().flatten().collect();
    }

    pub fn begin(&mut self) {
        self.path.truncate(0);
        self.base = self.at;
    }

    /// Whether the path has no point yet. A path says itself that it is empty as long as it has only its first.
    fn is_new(&self) -> bool {
        self.path.elements().is_empty()
    }

    fn there(&self, x: f64, y: f64) -> Point {
        let point = Point::new(x, y);
        if self.base == self.at { point } else { self.base.inverse() * self.at * point }
    }

    pub fn from(&mut self, x: f64, y: f64) {
        let there = self.there(x, y);
        self.path.move_to(there);
    }

    /// Begins a path there.
    pub fn start(&mut self, x: f64, y: f64) {
        self.begin();
        self.from(x, y);
    }

    pub fn to(&mut self, x: f64, y: f64) {
        let there = self.there(x, y);
        if self.is_new() { self.path.move_to(there) } else { self.path.line_to(there) }
    }

    /// Goes there by way of another point.
    pub fn by(&mut self, over: [f64; 2], to: [f64; 2]) {
        let (over, to) = (self.there(over[0], over[1]), self.there(to[0], to[1]));
        if self.is_new() {
            self.path.move_to(over);
        }
        self.path.quad_to(over, to);
    }

    /// Goes from point to point, each by way of the two before it.
    pub fn curve(&mut self, points: &[f64]) {
        for [ax, ay, bx, by, x, y] in points.as_chunks().0 {
            let [one, two, to] = [(*ax, *ay), (*bx, *by), (*x, *y)].map(|(x, y)| self.there(x, y));
            if self.is_new() {
                self.path.move_to(one);
            }
            self.path.curve_to(one, two, to);
        }
    }

    pub fn close(&mut self) {
        if !self.is_new() {
            self.path.close_path();
        }
    }

    /// Some of an oval that is turned by an angle, from one angle of it to another. Backwards, it goes the other way.
    pub fn oval(&mut self, at: [f64; 2], size: [f64; 2], angle: f64, from: f64, to: f64, backwards: bool) {
        let whole = if backwards { from - to >= TAU } else { to - from >= TAU };
        let turn = match (whole, backwards) {
            (true, false) => TAU,
            (true, true) => -TAU,
            (false, false) => (to - from).rem_euclid(TAU),
            (false, true) => -(from - to).rem_euclid(TAU),
        };
        let bow = Bow::new((at[0], at[1]), Vec2::new(size[0].abs(), size[1].abs()), from, turn, angle);
        let first = Vec2::new(size[0].abs() * from.cos(), size[1].abs() * from.sin());
        let first = Affine::rotate_about(angle, bow.center) * (bow.center + first);
        self.to(first.x, first.y);
        for part in bow.append_iter(CLOSE) {
            let part = if self.base == self.at { part } else { self.base.inverse() * self.at * part };
            self.path.push(part);
        }
    }

    pub fn arc(&mut self, x: f64, y: f64, radius: f64, from: f64, to: f64) {
        self.oval([x, y], [radius; 2], 0.0, from, to, false);
    }

    /// Begins a path that is a circle.
    pub fn circle(&mut self, x: f64, y: f64, radius: f64) {
        self.begin();
        self.arc(x, y, radius, 0.0, TAU);
    }

    /// Begins a path that is some of a circle.
    pub fn bow(&mut self, x: f64, y: f64, radius: f64, from: f64, to: f64) {
        self.begin();
        self.arc(x, y, radius, from, to);
    }

    /// Begins a path that is an oval.
    pub fn egg(&mut self, at: [f64; 2], size: [f64; 2], angle: f64) {
        self.begin();
        self.oval(at, size, angle, 0.0, TAU, false);
    }

    /// Begins a path that is a rectangle with round corners.
    pub fn slab(&mut self, [x, y, wide, tall]: [f64; 4], radius: f64) {
        self.begin();
        self.shape(&RoundedRect::new(x, y, x + wide, y + tall, radius).to_path(CLOSE));
    }

    /// Begins a path of straight lines.
    pub fn lines(&mut self, points: &[[f64; 2]]) {
        self.begin();
        points.iter().for_each(|[x, y]| self.to(*x, *y));
    }

    /// Adds what an outline says, in the letters of SVG.
    pub fn written(&mut self, outline: &str) {
        self.shape(&BezPath::from_svg(outline).unwrap_or_default());
    }

    pub fn shape(&mut self, shape: &BezPath) {
        let place = self.base.inverse() * self.at;
        self.path.extend(shape.iter().map(|part| place * part));
    }

    /// The path in the place where the pen is now, which is that of a paint and of the width of a line.
    fn settle(&mut self) {
        if self.base != self.at {
            self.path.apply_affine(self.at.inverse() * self.base);
            self.base = self.at;
        }
        self.ctx.set_transform(self.at);
    }

    fn wet(&mut self, paint: &Paint, place: Affine) {
        let alpha = self.alpha.clamp(0.0, 1.0) as f32;
        let paint = match paint.clone() {
            Brush::Solid(color) => Brush::Solid(color.multiply_alpha(alpha)),
            Brush::Gradient(gradient) if alpha < 1.0 => Brush::Gradient(gradient.multiply_alpha(alpha)),
            Brush::Gradient(gradient) => Brush::Gradient(gradient),
            Brush::Image(image) => Brush::Image(image.multiply_alpha(alpha)),
        };
        self.ctx.set_paint(paint);
        self.ctx.set_paint_transform(place);
    }

    pub fn fill(&mut self, paint: &Paint) {
        self.settle();
        self.wet(paint, Affine::IDENTITY);
        self.ctx.fill_path(&self.path);
    }

    pub fn line(&mut self, paint: &Paint, wide: f64) {
        self.settle();
        self.wet(paint, Affine::IDENTITY);
        self.stroke.width = wide;
        self.ctx.set_stroke(self.stroke.clone());
        self.ctx.stroke_path(&self.path);
    }

    /// Nothing more is drawn outside of the path, until the restore.
    pub fn clip(&mut self) {
        self.settle();
        self.ctx.push_clip_path(&self.path);
        self.clips += 1;
    }

    pub fn rect(&mut self, paint: &Paint, x: f64, y: f64, wide: f64, tall: f64) {
        self.ctx.set_transform(self.at);
        self.wet(paint, Affine::IDENTITY);
        self.ctx.fill_rect(&Rect::new(x, y, x + wide, y + tall));
    }

    pub fn disk(&mut self, x: f64, y: f64, radius: f64, ink: Rgb, alpha: f64) {
        self.ctx.set_transform(self.at);
        self.wet(&paint(ink, alpha), Affine::IDENTITY);
        self.ctx.fill_path(&vello_cpu::kurbo::Circle::new((x, y), radius.max(0.0)).to_path(CLOSE));
    }

    pub fn put(&mut self, sheet: &Sheet, x: f64, y: f64) {
        self.fit(sheet, x, y, sheet.wide(), sheet.tall());
    }

    /// Puts a picture down as wide and as tall as that.
    pub fn fit(&mut self, sheet: &Sheet, x: f64, y: f64, wide: f64, tall: f64) {
        self.cut(sheet, [0.0, 0.0, sheet.wide(), sheet.tall()], [x, y, wide, tall]);
    }

    /// Puts some of a picture down: from where, how wide and how tall, in it and here.
    pub fn cut(&mut self, sheet: &Sheet, of: [f64; 4], [x, y, wide, tall]: [f64; 4]) {
        let quality = if self.rough { ImageQuality::Low } else { ImageQuality::Medium };
        let sampler = ImageSampler::new().with_quality(quality);
        let image = Brush::Image(ImageBrush { image: ImageSource::Pixmap(sheet.0.clone()), sampler });
        let place = Affine::translate((x, y))
            * Affine::scale_non_uniform(wide / of[2], tall / of[3])
            * Affine::translate((-of[0], -of[1]));
        self.ctx.set_transform(self.at);
        self.wet(&image, place);
        self.ctx.fill_rect(&Rect::new(x, y, x + wide, y + tall));
        self.ctx.reset_paint_transform();
    }

    /// Draws some of it by itself, and puts that over the rest in another way.
    pub fn apart(&mut self, blend: BlendMode, draw: impl FnOnce(&mut Self)) {
        self.ctx.push_blend_layer(blend);
        draw(self);
        self.ctx.pop_layer();
    }

    pub fn blurred(&mut self, by: f64, draw: impl FnOnce(&mut Self)) {
        self.ctx.set_transform(self.at);
        let blur = FilterPrimitive::GaussianBlur {
            std_deviation_x: by as f32,
            std_deviation_y: by as f32,
            edge_mode: EdgeMode::None,
        };
        self.ctx.push_filter_layer(Filter::from_primitive(blur));
        draw(self);
        self.ctx.pop_layer();
    }

    /// A soft oval, from its middle, or from a circle in it, to its edge.
    pub fn wash(&mut self, at: [f64; 2], size: [f64; 2], angle: f64, inner: f64, stops: &[(f64, Rgb, f64)]) {
        self.save_at(at[0], at[1], angle, size[0], size[1]);
        self.rect(&radial([0.0, 0.0, inner], [0.0, 0.0, 1.0], stops), -1.0, -1.0, 2.0, 2.0);
        self.restore();
    }

    pub fn cloud(&mut self, x: f64, y: f64, size: [f64; 2], ink: Rgb, alpha: f64) {
        let stops = [(0.0, ink, alpha), (0.45, ink, alpha * 0.47), (1.0, ink, 0.0)];
        self.wash([x, y], size, 0.0, 0.0, &stops);
    }
}
