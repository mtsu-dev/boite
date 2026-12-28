//! The scene behind a conversation that has no message yet: drawn away from the frame, 30 times a second while someone
//! is there, and still once nobody has moved for half a minute.

mod drawer;
mod gallery;
mod hue;
mod pen;
mod picker;
mod scenes;
mod sums;

pub use hue::Chance;
pub use picker::show as picker;
pub use scenes::Scenery;

use crate::{
    app::Shown,
    experiments::Experiment,
    kept::Kept,
    motion::SLIDE,
    pages, pictures,
    theme::{Ground, RADIUS_LG, Theme},
};
use drawer::{Asked, Drawer};
use egui::{
    Color32, Context, PointerButton, Rect, Shape, TextureHandle, TextureOptions, Ui, Vec2, epaint::RectShape,
    layers::ShapeIdx, pos2, vec2,
};
use hue::Rgb;
use pen::Pen;
use std::{
    hash::{BuildHasher, RandomState},
    time::Duration,
};

/// In seconds.
const FRAME: f64 = 1.0 / 30.0;
/// Without a key, a wheel or a move for so long, it slows down until it is still.
const IDLE: f64 = 30.0;
/// How many pixels are drawn at most: a larger window shows them larger.
const MOST: f32 = 2_400_000.0;

/// What a scene is drawn on, and with which colours.
#[derive(Clone, Copy, PartialEq)]
pub struct Page {
    w: f64,
    h: f64,
    phone: bool,
    dark: bool,
    paper: Rgb,
    ink: Rgb,
    accent: Rgb,
}

/// Where the page was pressed, and how long ago.
#[derive(Clone, Copy)]
struct Tap {
    x: f64,
    y: f64,
    age: f64,
}

/// What the pointer does to a scene: where it is, how far from the middle, and how much of it is felt.
#[derive(Clone)]
struct Input {
    x: f64,
    y: f64,
    dx: f64,
    dy: f64,
    power: f64,
    /// How many times it came.
    gesture: u32,
    taps: Vec<Tap>,
}

trait Scene {
    fn draw(&mut self, pen: &mut Pen, t: f64, input: &Input);
}

impl Page {
    /// A tall one, or a wide one.
    fn new(phone: bool, theme: &Theme, paper: Color32) -> Self {
        // Only the accent has a hue.
        let grey = |ink: Color32| {
            let [red, green, blue] = [ink.r(), ink.g(), ink.b()].map(u32::from);
            [((2 * red + 7 * green + blue + 5) / 10) as u8; 3]
        };
        let (paper, ink) = (grey(paper), grey(theme.foreground));
        let accent = [theme.accent.r(), theme.accent.g(), theme.accent.b()];
        let (w, h) = if phone { (390.0, 784.0) } else { (1170.0, 794.0) };
        Self { w, h, phone, dark: paper[0] < ink[0], paper, ink, accent }
    }
}

impl Input {
    fn new(page: &Page) -> Self {
        Self { x: page.w / 2.0, y: page.h / 2.0, dx: 0.0, dy: 0.0, power: 0.0, gesture: 0, taps: Vec::new() }
    }

    /// Goes some of the way to where the pointer is.
    fn follow(&mut self, to: &Self, dt: f64) {
        let ease = 1.0 - (-dt * 9.5).exp();
        let ways = [(&mut self.x, to.x), (&mut self.y, to.y), (&mut self.dx, to.dx), (&mut self.dy, to.dy)];
        ways.into_iter().chain([(&mut self.power, to.power)]).for_each(|(at, to)| *at += (to - *at) * ease);
        if to.power == 0.0 && self.power < 0.001 {
            self.power = 0.0;
        }
        self.taps.iter_mut().for_each(|tap| tap.age += dt);
        self.taps.retain(|tap| tap.age <= 4.0);
    }
}

/// Where it all is on the window: how many pixels are drawn, how many of them to a point, where the scene is, and what
/// is calm.
#[derive(Clone, Copy, PartialEq)]
struct Laid {
    page: Page,
    size: [u16; 2],
    scale: f64,
    frame: [f64; 4],
    calm: [f64; 4],
}

impl Laid {
    /// The scene fills the page around its heart: some of the difference is stretched, the rest is out of view.
    fn new(ui: &Ui, place: Rect, words: Rect, heart: Rect) -> Self {
        let (theme, size) = (Theme::of(ui.ctx()), place.size());
        let page = Page::new(size.x < size.y * 0.85, &theme, theme.seen(ui.ctx(), Ground::Page, place.center()));
        let side = ui.input(|input| input.max_texture_side) as f32;
        let scale = ui.pixels_per_point().min(2.0).min((MOST / size.x / size.y).sqrt()).min(side / size.max_elem());
        let [w, h] = [page.w as f32, page.h as f32];
        let fills = (size.x / w).max(size.y / h) * 0.84;
        let wide = vec2((w * fills).max(size.x), (h * fills).max(size.y));
        let at = (size - wide) * ((heart.center() - place.min) / size);
        let calm = words.translate(-place.min.to_vec2());
        Self {
            page,
            size: [size.x, size.y].map(|side| (side * scale).round().max(1.0) as u16),
            scale: scale.into(),
            frame: [at.x, at.y, wide.x, wide.y].map(f64::from),
            calm: [calm.left(), calm.top(), calm.width(), calm.height()].map(f64::from),
        }
    }
}

/// The one that is drawn.
struct Live {
    drawer: Drawer,
    scene: Scenery,
    picture: Option<TextureHandle>,
    /// When its first picture came.
    came: f64,
    laid: Laid,
    /// The picture is not that of the page as it is.
    dirty: bool,
    time: f64,
    idle: f64,
    speed: f64,
    /// When it last moved, unless it was still since.
    last: Option<f64>,
    input: Input,
    target: Input,
}

#[derive(Default)]
pub struct Backdrop {
    /// The one that chance gave this page.
    lot: Option<Scenery>,
    wanted: Option<Scenery>,
    live: Option<Box<Live>>,
}

impl Backdrop {
    /// Which scene a new conversation has: chance gives another each time one is opened. What nothing shows goes.
    pub fn tend(&mut self, ctx: &Context, shown: Shown, kept: &Kept) {
        if shown != Shown::Settings(pages::Page::Appearance) {
            gallery::leave(ctx);
        }
        if shown != Shown::Nothing && shown.draft().is_none() {
            *self = Self::default();
            return;
        }
        let chosen = kept.look.backdrop;
        let lot = || Scenery::ALL[(RandomState::new().hash_one(0) % Scenery::ALL.len() as u64) as usize];
        self.wanted = match chosen {
            _ if !kept.experiments.is_on(Experiment::DraftBackdrop) => None,
            Scenery::Off => None,
            Scenery::Random => Some(*self.lot.get_or_insert_with(lot)),
            scene => Some(scene),
        };
    }

    /// Puts the scene under what is already drawn, calm behind the words and built around them and the box.
    pub fn show(&mut self, ui: &Ui, place: Rect, [words, field]: [Rect; 2], under: ShapeIdx) {
        // The edge of the page stays.
        let place = place.shrink(1.0);
        let Some(scene) = self.wanted.filter(|_| place.is_positive()) else {
            self.live = None;
            return;
        };
        let laid = Laid::new(ui, place, words, words.union(field));
        if self.live.as_ref().is_none_or(|live| live.scene != scene) {
            self.live = Drawer::new(ui.ctx()).ok().map(|drawer| Box::new(Live::new(drawer, scene, laid)));
        }
        let Some(live) = &mut self.live else { return };
        live.lay(laid);
        live.point(ui, place, field);
        live.run(ui.ctx());
        live.paint(ui, place, under);
    }
}

impl Live {
    fn new(drawer: Drawer, scene: Scenery, laid: Laid) -> Self {
        Self {
            drawer,
            scene,
            picture: None,
            came: 0.0,
            laid,
            dirty: true,
            time: 0.0,
            idle: 0.0,
            speed: 1.0,
            last: None,
            input: Input::new(&laid.page),
            target: Input::new(&laid.page),
        }
    }

    fn lay(&mut self, laid: Laid) {
        if laid.page.phone != self.laid.page.phone {
            (self.input, self.target) = (Input::new(&laid.page), Input::new(&laid.page));
        }
        self.dirty |= laid != self.laid;
        self.laid = laid;
    }

    /// Feels the pointer where it is on the scene, not on what a person presses or writes in.
    fn point(&mut self, ui: &Ui, place: Rect, field: Rect) {
        let (at, pressed, stirs) = ui.input(|input| {
            let pointer = &input.pointer;
            (pointer.latest_pos(), pointer.button_pressed(PointerButton::Primary), !input.events.is_empty())
        });
        if stirs {
            self.idle = 0.0;
        }
        let ctx = ui.ctx();
        let hovered = ctx.interaction_snapshot(|seen| seen.hovered.clone());
        let is_busy = hovered
            .iter()
            .any(|id| ctx.read_response(*id).is_some_and(|on| on.sense.senses_click() || on.sense.senses_drag()));
        let felt = at.filter(|at| ui.rect_contains_pointer(place) && !is_busy && !field.contains(*at));
        let Some(at) = felt.filter(|_| self.last.is_some()) else {
            self.target.power = 0.0;
            return;
        };
        let ([x, y, wide, tall], page) = (self.laid.frame, &self.laid.page);
        let at = at - place.min;
        let (u, v) = ((f64::from(at.x) - x) / wide, (f64::from(at.y) - y) / tall);
        (self.target.x, self.target.y) = (u * page.w, v * page.h);
        (self.target.dx, self.target.dy) = (2.0 * u - 1.0, 2.0 * v - 1.0);
        if self.target.power == 0.0 {
            (self.input.x, self.input.y) = (self.target.x, self.target.y);
            self.input.gesture += 1;
        }
        self.target.power = 1.0;
        if pressed && self.input.taps.len() < 40 {
            self.input.taps.push(Tap { x: self.target.x, y: self.target.y, age: 0.0 });
        }
    }

    /// Asks for the next picture when it is due, or for one that is still.
    fn run(&mut self, ctx: &Context) {
        let now = ctx.input(|input| input.time);
        if let Some(picture) = self.drawer.take() {
            if let Some(held) = &mut self.picture {
                pictures::over(held, picture);
            } else {
                self.picture = Some(ctx.load_texture("backdrop", picture, TextureOptions::LINEAR));
                self.came = now;
            }
        }
        let is_there = ctx.input(|input| input.viewport().focused.unwrap_or(input.focused));
        let runs = is_there && (self.idle < IDLE || self.speed >= 0.01);
        if self.drawer.is_busy {
            // The one that is late says when it is there only while nothing else moves.
            if runs {
                ctx.request_repaint_after(Duration::from_secs_f64(FRAME / 6.0));
            }
            return;
        }
        if !runs {
            self.last = None;
            if self.dirty {
                self.ask(true);
            }
            return;
        }
        let since = self.last.map(|last| now - last);
        // A frame of the screen that comes a little early is the one.
        if since.is_none_or(|since| since >= FRAME - 0.004) {
            let dt = since.unwrap_or_default().min(0.075);
            self.last = Some(now);
            self.idle += dt;
            self.speed += (f64::from(u8::from(self.idle < IDLE)) - self.speed) * (1.0 - (-dt * 1.5).exp());
            self.time += dt * self.speed;
            self.input.follow(&self.target, dt * self.speed);
            self.ask(self.picture.is_none());
        }
        let next = self.last.map_or(FRAME, |last| last + FRAME - now);
        ctx.request_repaint_after(Duration::from_secs_f64(next.max(0.001)));
    }

    fn ask(&mut self, wakes: bool) {
        self.dirty = false;
        let asked = Asked { scene: self.scene, laid: self.laid, time: self.time, input: self.input.clone(), wakes };
        self.drawer.ask(asked);
    }

    fn paint(&self, ui: &Ui, place: Rect, under: ShapeIdx) {
        let Some(picture) = &self.picture else { return };
        let share = ((ui.input(|input| input.time) - self.came) as f32 / SLIDE).clamp(0.0, 1.0);
        if share < 1.0 {
            ui.ctx().request_repaint();
        }
        // What is behind the page shows through it: a material, or the fade of Grain.
        let theme = Theme::of(ui.ctx());
        let whole = match (theme.glass, theme.grain) {
            (true, _) => 0.9,
            (_, true) => 0.62,
            _ => 1.0,
        };
        let all = Rect::from_min_size(pos2(0.0, 0.0), Vec2::splat(1.0));
        let ink = Color32::WHITE.gamma_multiply(share * whole);
        let shape = RectShape::filled(place, RADIUS_LG, ink).with_texture(picture.id(), all);
        ui.painter().set(under, Shape::Rect(shape));
    }
}

#[cfg(test)]
mod tests {
    use super::{hue::paint, pen::sheet};

    #[test]
    fn a_shape_of_straight_lines_is_filled_and_drawn() {
        let drawn = sheet(30.0, 30.0, |pen| {
            pen.lines(&[[2.0, 2.0], [28.0, 2.0], [2.0, 28.0]]);
            pen.close();
            pen.fill(&paint([255; 3], 1.0));
            pen.lines(&[[29.0, 10.0], [29.0, 28.0]]);
            pen.line(&paint([255; 3], 1.0), 2.0);
        });
        let shows = |x: usize, y: usize| drawn.0.data_as_u8_slice()[(y * 30 + x) * 4 + 3];
        assert_eq!([shows(8, 8), shows(22, 22), shows(28, 20)], [255, 0, 255]);
    }
}
