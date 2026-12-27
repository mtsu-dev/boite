//! The Whip: a rope that hangs from the pointer, over all of the window. A quick hand has it crack, which shakes the
//! window, and each crack is counted by the core on the conversation on screen. Nothing of it is there until a person
//! switches it on, and no frame is drawn for a rope that hangs still.

mod crack;
mod rope;
mod shake;

use crate::{
    app::Order,
    link::Link,
    sheet::{Look, Setter, press},
    store::News,
    texts::Text,
    theme::{RADIUS_MD, Theme, icon},
};
use api::{
    ThreadId, code,
    whips::{Record, RecordParams},
};
use crack::Crack;
use egui::{
    Area, Color32, Context, CursorIcon, Id, Key, LayerId, Modifiers, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui,
    Vec2, pos2,
};
use rope::{POINTS, Point, Rope};
use shake::Shake;

const THROW: Text = Text("Throw the whip", "Sortir le fouet");
const DROP: Text = Text("Drop the whip", "Lâcher le fouet");

/// The rope goes on by steps of this many milliseconds, whatever the screen, and by no more of them in a frame.
const STEP: f64 = 1000.0 / 60.0;
const MOST: f64 = 3.0;
/// A point that goes no further than this in a step does not move.
const STILL: f64 = 0.05;

const TALL: f32 = 32.0;
/// How thick it is at the handle and at the tip, what its first links have more, and its edge.
const THICK: [f32; 2] = [7.0, 5.0];
const HANDLE: (usize, f32) = (2, 5.0);
const EDGE: f32 = 3.0;
/// How many lines a link is drawn with.
const LINES: usize = 6;

#[derive(Clone, Copy, Debug)]
pub enum Wish {
    /// Throws it from there, or from the middle, or drops the one that is out.
    Turn(Option<Pos2>),
    /// It cracked.
    Crack,
}

#[derive(Default)]
pub struct Whip {
    out: Option<Out>,
    shake: Option<Shake>,
}

struct Out {
    rope: Rope,
    crack: Crack,
    pointer: Pos2,
    /// When it was last drawn, and what was left then of a step, in milliseconds.
    last: f64,
    rest: f64,
}

/// The way to it, at the foot of the list. Says whether it is on.
pub fn button(ui: &Ui, set: &Setter, is_out: Option<bool>, center: Pos2, orders: &mut Vec<Order>) -> bool {
    let (Some(is_out), theme) = (is_out, set.theme) else { return false };
    let place = Rect::from_center_size(center, Vec2::splat(TALL));
    if is_out {
        ui.painter().rect(place, RADIUS_MD, theme.active, Theme::hairline(theme.edge), StrokeKind::Inside);
    }
    let name = set.words.say(if is_out { DROP } else { THROW });
    let pressed = press(ui, Id::unique("whip"), place, name, Look::Bare, theme).on_hover_text(name);
    ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_toggled(is_out.into()));
    if pressed.clicked() {
        orders.push(Order::Whip(Wish::Turn(pressed.interact_pointer_pos())));
    }
    let ink = if is_out { theme.foreground } else { theme.muted };
    let mark = set.icon(icon::WHIP, 17.0, ink);
    ui.painter().galley(center - mark.size() / 2.0, mark, ink);
    true
}

/// Has the core count one, on no conversation when it knows none by that name.
pub fn count(link: &Link, thread_id: Option<ThreadId>) {
    link.try_ask::<Record>(RecordParams { thread_id }, move |answer| match answer {
        Ok(_) => News::Whipped,
        Err(problem) if problem.code == code::NOT_FOUND && thread_id.is_some() => News::Unwhipped,
        Err(problem) => News::Refused(problem.message),
    });
}

impl Whip {
    /// Whether a person holds it.
    pub fn is_held(&self) -> bool {
        self.out.as_ref().is_some_and(|out| !out.rope.falls)
    }

    pub fn turn(&mut self, ctx: &Context, from: Option<Pos2>) {
        if self.is_held() {
            return self.drop();
        }
        let (all, last) = (ctx.content_rect(), millis(ctx));
        let pointer = from.unwrap_or(all.center());
        let rope = Rope::new(wide(pointer), wide(all.max), last);
        let crack = self.out.take().map_or_else(Crack::new, |out| out.crack);
        self.out = Some(Out { rope, crack, pointer, last, rest: 0.0 });
    }

    /// Lets go of it: it falls out of the window.
    pub fn drop(&mut self) {
        self.out.iter_mut().for_each(|out| out.rope.falls = true);
    }

    pub fn crack(&mut self, ctx: &Context) {
        self.out.iter().for_each(|out| out.crack.sounds());
        self.shake.get_or_insert_with(|| Shake::new(ctx));
    }

    /// Before anything else hears of the keyboard.
    pub fn keys(&mut self, ui: &Ui) {
        if self.is_held() && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            self.drop();
        }
    }

    /// Draws it over all there is, then shakes that. It has no frame to itself while it hangs still.
    pub fn show(&mut self, ui: &Ui, set: &Setter, orders: &mut Vec<Order>) {
        let ctx = ui.ctx();
        if let Some(out) = &mut self.out {
            let layer = out.cover(ctx);
            if out.goes_on(ctx) {
                orders.push(Order::Whip(Wish::Crack));
            }
            if out.rope.is_gone(ctx.content_rect().bottom().into()) {
                self.out = None;
            } else {
                let painter = ctx.layer_painter(layer);
                draw(&out.rope.points, set.theme, |shape| {
                    painter.add(shape);
                });
            }
        }
        self.shake.take_if(|shake| !shake.show(ctx));
    }
}

impl Out {
    /// Covers the window while it is held: the next press anywhere drops it, and does nothing else.
    fn cover(&mut self, ctx: &Context) -> LayerId {
        let (all, falls) = (ctx.content_rect(), self.rope.falls);
        let area = Area::new(Id::unique("the rope")).order(egui::Order::Tooltip).fixed_pos(all.min);
        let area = area.constrain(false).interactable(!falls).show(ctx, |ui| {
            if falls {
                return;
            }
            let held = ui.allocate_exact_size(all.size(), Sense::click_and_drag()).1;
            ui.set_cursor_icon(CursorIcon::None);
            if held.is_pointer_button_down_on() || held.clicked() || held.secondary_clicked() {
                self.rope.falls = true;
            }
        });
        area.response.layer_id
    }

    /// Goes on by the steps that are due. Says whether it cracked.
    fn goes_on(&mut self, ctx: &Context) -> bool {
        let (now, size) = (millis(ctx), wide(ctx.content_rect().max));
        let before = self.pointer;
        self.pointer = ctx.input(|input| input.pointer.latest_pos()).unwrap_or(before);
        self.rest = (self.rest + now - self.last).min(STEP * MOST);
        self.last = now;
        let mut cracks = false;
        while self.rest >= STEP {
            self.rest -= STEP;
            cracks |= self.rope.step(wide(self.pointer), size, now);
        }
        if self.rope.falls || self.pointer != before || self.rope.speed() > STILL {
            ctx.request_repaint();
        }
        cracks
    }
}

fn millis(ctx: &Context) -> f64 {
    ctx.input(|input| input.time) * 1000.0
}

fn wide(at: Pos2) -> [f64; 2] {
    [at.x.into(), at.y.into()]
}

/// The rope as a curve through its points: an edge in the color of the ground under all of it, then the rope.
fn draw(points: &[Point; POINTS], theme: &Theme, mut add: impl FnMut(Shape)) {
    let at = |nth: isize| {
        let of = |nth: usize| points[nth].at;
        // It goes on a little at both ends as it does there.
        let on = |a: [f64; 2], b: [f64; 2]| [2.0 * a[0] - b[0], 2.0 * a[1] - b[1]];
        match usize::try_from(nth) {
            Err(_) => on(of(0), of(1)),
            Ok(nth) if nth >= POINTS => on(of(POINTS - 1), of(POINTS - 2)),
            Ok(nth) => of(nth),
        }
    };
    let link = |nth: usize| {
        let nth = nth as isize;
        let around = [-1, 0, 1, 2].map(|by| at(nth + by));
        (0..=LINES).map(move |line| curve(around, line as f64 / LINES as f64)).collect::<Vec<_>>()
    };
    let links: Vec<_> = (0..POINTS - 1).map(link).collect();
    let whole = |links: &[Vec<Pos2>]| {
        let mut all = links.concat();
        all.dedup();
        all
    };
    let mut line = |along: Vec<Pos2>, thick: f32, ink: Color32| {
        for end in [along[0], along[along.len() - 1]] {
            add(Shape::circle_filled(end, thick / 2.0, ink));
        }
        add(Shape::line(along, Stroke::new(thick, ink)));
    };
    line(whole(&links), THICK[1] + 2.0 * EDGE, theme.background);
    line(whole(&links[..HANDLE.0]), THICK[0] + HANDLE.1 + 2.0 * EDGE, theme.background);
    for (nth, link) in links.into_iter().enumerate() {
        let part = nth as f32 / (POINTS - 2) as f32;
        let more = if nth < HANDLE.0 { HANDLE.1 } else { 0.0 };
        line(link, THICK[0] + (THICK[1] - THICK[0]) * part + more, theme.foreground);
    }
}

/// Between the two in the middle of four points, as a curve that goes through all of them.
fn curve(around: [[f64; 2]; 4], t: f64) -> Pos2 {
    let [x, y] = [0, 1].map(|side| {
        let [a, b, c, d] = around.map(|at| at[side]);
        let (first, second, third) = (c - a, 2.0 * a - 5.0 * b + 4.0 * c - d, 3.0 * (b - c) + d - a);
        (b + 0.5 * t * (first + t * (second + t * third))) as f32
    });
    pos2(x, y)
}
