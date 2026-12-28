//! Motion: what changed goes to its new place in a fraction of a second, and once it is there no frame is drawn. What
//! opens over the page grows into its place and what closes fades away, without a word from whoever draws it.

use egui::{
    Color32, Context, Id, LayerId, Order, Plugin, Rect, Shape, Ui, Vec2, ViewportId,
    emath::TSTransform,
    epaint::shape_transform::adjust_colors,
    layers::{PaintList, ShapeIdx},
    lerp, vec2,
};
use std::collections::HashMap;

/// How long a surface takes to open, to fold, to move or to leave.
pub const SLIDE: f32 = 0.2;
/// What a button, a switch or a ground takes under the pointer.
pub const TURN: f32 = 0.15;
/// A move is drawn from one frame in: its first picture is already on its way.
const LEAD: f64 = 0.016;
/// It starts at speed and settles.
const CURVE: [f32; 4] = [0.2, 0.0, 0.0, 1.0];
/// It is nearly there at once, and takes its time for the rest.
const SETTLES: [f32; 4] = [0.22, 1.0, 0.36, 1.0];
/// How much smaller a menu is as it comes, and how far under its place a notice is.
const LESS: f32 = 0.03;
const UNDER: f32 = 4.0;

#[derive(Clone, Copy)]
struct Way {
    from: f32,
    to: f32,
    since: f64,
}

/// The curve of a style sheet, `share` of its time gone.
pub fn bezier([ax, ay, bx, by]: [f32; 4], share: f32) -> f32 {
    if share <= 0.0 || share >= 1.0 {
        return share.clamp(0.0, 1.0);
    }
    let on = |a: f32, b: f32, at: f32| {
        let rest = 1.0 - at;
        3.0 * rest * rest * at * a + 3.0 * rest * at * at * b + at * at * at
    };
    // Across it only ever grows: twenty halves are finer than a pixel.
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..20 {
        let middle = (low + high) / 2.0;
        if on(ax, bx, middle) < share { low = middle } else { high = middle }
    }
    on(ay, by, (low + high) / 2.0)
}

/// How long something takes, and along which curve.
#[derive(Clone, Copy)]
struct Pace {
    time: f32,
    curve: [f32; 4],
}

impl Pace {
    /// How much of it is done, and whether it is over.
    fn done(self, now: f64, since: f64) -> (f32, bool) {
        let share = ((now - since + LEAD) as f32 / self.time).min(1.0);
        (bezier(self.curve, share), share >= 1.0)
    }
}

/// How much of a move is done that began then.
fn done(now: f64, since: f64) -> (f32, bool) {
    Pace { time: SLIDE, curve: CURVE }.done(now, since)
}

/// How something of the page itself comes into its place: from how far, from how strong, and how fast.
#[derive(Clone, Copy)]
pub struct Arrival {
    from: Vec2,
    seen: f32,
    pace: Pace,
}

impl Arrival {
    /// What was said, as it comes.
    pub const SAID: Self = Self { from: vec2(0.0, UNDER), seen: 0.0, pace: Pace { time: 0.22, curve: SETTLES } };
    /// A paragraph, as its first words are written.
    pub const WORDS: Self = Self { from: vec2(0.0, 3.0), ..Self::SAID };
    /// Something to press that comes over the page.
    pub const BUTTON: Self = Self { from: vec2(0.0, UNDER), seen: 0.0, pace: Pace { time: SLIDE, curve: CURVE } };

    /// A page that takes the place of another, from the side where its place is.
    pub const fn page(side: f32) -> Self {
        Self { from: vec2(side, 0.0), seen: 0.4, ..Self::BUTTON }
    }
}

/// Draws something that began to come at that moment. What it draws moves, not what a pointer finds there, and once it
/// is in its place it is drawn as if it had always been.
pub fn arrive<R>((ctx, layer): (&Context, LayerId), how: Arrival, since: f64, draw: impl FnOnce() -> R) -> R {
    let (share, over) = how.pace.done(ctx.input(|input| input.time), since);
    if over || is_still(ctx) {
        return draw();
    }
    let first = ctx.graphics_mut(|all| all.entry(layer).next_idx());
    let drawn = draw();
    let (by, seen) = (how.from * (1.0 - share), lerp(how.seen..=1.0, share));
    ctx.graphics_mut(|all| {
        let list = all.entry(layer);
        for nth in first.0..list.next_idx().0 {
            list.mutate_shape(ShapeIdx(nth), |one| {
                one.shape.translate(by);
                fade(&mut one.shape, seen);
            });
        }
    });
    ctx.request_repaint();
    drawn
}

/// A text fades as it is painted: its letters are shared with the frames to come.
fn fade(shape: &mut Shape, seen: f32) {
    match shape {
        Shape::Vec(all) => all.iter_mut().for_each(|one| fade(one, seen)),
        Shape::Text(text) => text.opacity_factor *= seen,
        other => adjust_colors(other, move |ink| *ink = ink.gamma_multiply(seen)),
    }
}

/// Since when something is there that is drawn at every pass for as long as it is.
pub fn entered(ctx: &Context, id: Id) -> f64 {
    let (now, pass) = (ctx.input(|input| input.time), ctx.cumulative_pass_nr());
    ctx.data_mut(|data| {
        let known = data.get_temp_mut_or(id, (now, pass));
        if known.1 + 1 < pass {
            known.0 = now;
        }
        known.1 = pass;
        known.0
    })
}

/// What the pointer is on, and what it left a moment ago, with the last pass each was drawn in.
type Pointed = HashMap<Id, (Way, u64)>;

fn pointed() -> Id {
    Id::unique("pointed")
}

/// Nearly nothing is lit, and that is all that is asked of the most of them: looked up in place, with nothing copied.
fn way(ctx: &Context, id: Id) -> Option<(Way, u64)> {
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Pointed>(pointed()).get(&id).copied())
}

fn at((way, _): (Way, u64), now: f64) -> (f32, bool) {
    let (share, over) = Pace { time: TURN, curve: SETTLES }.done(now, way.since);
    (lerp(way.from..=way.to, share), over)
}

/// How lit something is that lights up under the pointer. It is asked for all that can be pressed, at every frame: only
/// what is lit, or was a moment ago, is remembered.
pub fn light(ctx: &Context, id: Id, on: bool) -> f32 {
    if !on && way(ctx, id).is_none() {
        return 0.0;
    }
    let (now, pass) = (ctx.input(|input| input.time), ctx.cumulative_pass_nr());
    let (value, over) = ctx.data_mut(|data| {
        let still = data.get_temp(still()).unwrap_or(false);
        let all = data.get_temp_mut_or_default::<Pointed>(pointed());
        // One that was not drawn the last time is not on its way any more.
        let known = all.get(&id).copied().filter(|(_, seen)| seen + 1 >= pass);
        if known.is_none() && !on {
            return (0.0, true);
        }
        let to = f32::from(u8::from(on));
        let known = known.unwrap_or_else(|| {
            all.retain(|_, (_, seen)| *seen + 1 >= pass);
            (Way { from: 0.0, to: 0.0, since: f64::NEG_INFINITY }, pass)
        });
        let way = if known.0.to == to {
            known.0
        } else {
            Way { from: at(known, now).0, to, since: if still { f64::NEG_INFINITY } else { now } }
        };
        let (value, over) = at((way, pass), now);
        if over && !on {
            all.remove(&id);
        } else {
            all.insert(id, (way, pass));
        }
        (value, over)
    });
    if !over {
        ctx.request_repaint();
    }
    value
}

/// The same for what was asked for already in this pass.
pub fn lit(ctx: &Context, id: Id) -> f32 {
    let Some(known) = way(ctx, id).filter(|(_, seen)| *seen == ctx.cumulative_pass_nr()) else { return 0.0 };
    at(known, ctx.input(|input| input.time)).0
}

/// A colour on its way to another, in that time. The first time it is that one at once, and so it is after a while out of sight.
pub fn tint(ctx: &Context, id: Id, to: Color32, time: f32) -> Color32 {
    let (now, pass, still) = (ctx.input(|input| input.time), ctx.cumulative_pass_nr(), is_still(ctx));
    let pace = Pace { time, curve: if time < SLIDE { SETTLES } else { CURVE } };
    let (ink, over) = ctx.data_mut(|data| {
        let known = data.get_temp_mut_or(id, (to, to, f64::NEG_INFINITY, pass));
        let seen = |(from, to, since, _): (Color32, Color32, f64, u64)| {
            let (share, over) = pace.done(now, since);
            (from.lerp_to_gamma(to, share), over)
        };
        if known.3 + 1 < pass || still {
            *known = (to, to, f64::NEG_INFINITY, pass);
        } else if known.1 != to {
            *known = (seen(*known).0, to, now, pass);
        }
        known.3 = pass;
        seen(*known)
    });
    if !over {
        ctx.request_repaint();
    }
    ink
}

fn still() -> Id {
    Id::unique("still")
}

/// Whether the person asked their system for no motion: what changes is in its place at once.
pub fn is_still(ctx: &Context) -> bool {
    ctx.data(|data| data.get_temp(still())).unwrap_or(false)
}

/// How long something takes that egui moves: no time for who asked for no motion.
pub fn takes(ctx: &Context, time: f32) -> f32 {
    if is_still(ctx) { 0.0 } else { time }
}

/// Says whether they did.
pub fn hold(ctx: &Context, is: bool) {
    if is_still(ctx) != is {
        ctx.data_mut(|data| data.insert_temp(still(), is));
        ctx.all_styles_mut(|style| style.animation_time = if is { 0.0 } else { SLIDE });
        ctx.request_repaint();
    }
}

/// Where a value is on its way to `to`. The first time it is there at once.
pub fn glide(ctx: &Context, id: Id, to: f32) -> f32 {
    let now = ctx.input(|input| input.time);
    let known = ctx.data(|data| data.get_temp::<Way>(id));
    let mut way = known.unwrap_or(Way { from: to, to, since: f64::NEG_INFINITY });
    let at = |way: Way| {
        let (share, over) = done(now, way.since);
        (lerp(way.from..=way.to, share), over)
    };
    if way.to != to {
        way = Way { from: at(way).0, to, since: if is_still(ctx) { f64::NEG_INFINITY } else { now } };
    }
    if known.is_none_or(|known| known.to != to) {
        ctx.data_mut(|data| data.insert_temp(id, way));
    }
    let (value, over) = at(way);
    if !over {
        ctx.request_repaint();
    }
    value
}

/// How far what began at this moment is, from nothing to all of its way, at the pace of what glides.
pub fn since(ctx: &Context, began: f64) -> f32 {
    let share = ((ctx.input(|input| input.time) - began) as f32 / SLIDE).clamp(0.0, 1.0);
    if share < 1.0 {
        ctx.request_repaint();
    }
    1.0 - (1.0 - share).powi(5)
}

/// How strong something is that breathes: all of it, down to `low` and back in this many seconds.
pub fn breathes(ctx: &Context, period: f64, low: f32) -> f32 {
    if is_still(ctx) {
        return 1.0;
    }
    ctx.request_repaint_after_secs(1.0 / 60.0);
    let deep = 1.0 - ((ctx.input(|input| input.time) / period).fract() as f32 * 2.0 - 1.0).abs();
    1.0 - (1.0 - low) * deep * deep * (3.0 - 2.0 * deep)
}

/// How much of a turn between off and on is done.
pub fn turn(ctx: &Context, id: Id, on: bool) -> f32 {
    ctx.animate_bool_with_time(id, on, takes(ctx, TURN))
}

/// How something over the page comes and goes.
#[derive(Clone, Copy, Default, PartialEq)]
pub enum Comes {
    /// It grows into its place, as a menu.
    #[default]
    Grown,
    /// It rises into it, as a notice.
    Risen,
    /// It is part of the window, or follows the hand.
    AtOnce,
}

/// Says it of the area with this id, which grows when nobody does.
pub fn comes(ctx: &Context, area: Id, how: Comes) {
    ctx.data_mut(|data| data.insert_temp(area.with("comes"), how));
}

/// What is over the page, as it was last drawn.
struct Over {
    since: f64,
    /// When it was not drawn any more.
    left: Option<f64>,
    how: Comes,
    drawn: PaintList,
}

/// Moves what comes over the page and what leaves it.
#[derive(Default)]
pub struct Overs(HashMap<(ViewportId, LayerId), Over>);

/// The shapes that move: behind a window that asks something, the page darkens where it is.
fn moved(list: &PaintList, screen: Rect) -> ShapeIdx {
    let veil =
        list.all_entries().take(1).any(|one| matches!(&one.shape, Shape::Rect(one) if one.rect.contains_rect(screen)));
    ShapeIdx(usize::from(veil))
}

fn bounds(list: &PaintList, from: ShapeIdx) -> Rect {
    let seen = list.all_entries().skip(from.0).map(|one| one.shape.visual_bounding_rect().intersect(one.clip_rect));
    seen.filter(Rect::is_positive).fold(Rect::NOTHING, Rect::union)
}

/// Where what is `share` there is drawn.
fn place(how: Comes, share: f32, rect: Rect) -> TSTransform {
    let rest = 1.0 - share;
    match how {
        Comes::Grown => {
            let scale = 1.0 - LESS * rest;
            TSTransform::new(rect.center().to_vec2() * (1.0 - scale), scale)
        }
        Comes::Risen => TSTransform::from_translation(vec2(0.0, UNDER * rest)),
        Comes::AtOnce => TSTransform::from_translation(Vec2::ZERO),
    }
}

impl Plugin for Overs {
    fn debug_name(&self) -> &'static str {
        "overs"
    }

    fn on_end_pass(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        // The small window over the icon is drawn within a frame of the large one, and knows none of its layers.
        let window = ctx.viewport_id();
        if is_still(&ctx) {
            self.0.clear();
            return;
        }
        let (now, screen) = (ctx.input(|input| input.time), ctx.content_rect());
        let layers = ctx.memory(|memory| {
            let over = |layer: &LayerId| matches!(layer.order, Order::Foreground | Order::Tooltip);
            memory.layer_ids().filter(over).collect::<Vec<_>>()
        });
        let mut here = Vec::new();
        for layer in layers {
            let how = ctx.data(|data| data.get_temp(layer.id.with("comes"))).unwrap_or_default();
            if how == Comes::AtOnce {
                continue;
            }
            // Before it is seen, it is laid out once and nothing of it is drawn.
            let is_seen = |list: &PaintList| list.all_entries().any(|one| !matches!(one.shape, Shape::Noop));
            let Some(drawn) = ctx.graphics(|all| all.get(layer).filter(|list| is_seen(list)).cloned()) else {
                continue;
            };
            here.push(layer);
            let over = self.0.entry((window, layer)).or_insert(Over {
                since: now,
                left: None,
                how,
                drawn: PaintList::default(),
            });
            if over.left.take().is_some() {
                over.since = now;
            }
            over.drawn = drawn;
            let (share, there) = done(now, over.since);
            if !there {
                let from = moved(&over.drawn, screen);
                let to = place(how, share, bounds(&over.drawn, from));
                ctx.graphics_mut(|all| {
                    let list = all.entry(layer);
                    list.transform_range(from, list.next_idx(), to);
                });
                ctx.request_repaint();
            }
        }
        self.0.retain(|(of, layer), over| {
            if *of != window || here.contains(layer) {
                return true;
            }
            let (gone, over_with) = done(now, *over.left.get_or_insert(now));
            if over_with {
                return false;
            }
            let from = moved(&over.drawn, screen);
            // A notice fades where it is.
            let how = if over.how == Comes::Risen { Comes::AtOnce } else { over.how };
            let to = place(how, 1.0 - gone, bounds(&over.drawn, from));
            let mut painter = ctx.layer_painter(LayerId::new(layer.order, layer.id.with("leaves")));
            painter.set_opacity(1.0 - gone);
            for (nth, one) in over.drawn.all_entries().enumerate() {
                let (mut shape, mut clip) = (one.shape.clone(), one.clip_rect);
                if nth >= from.0 {
                    shape.transform(to);
                    clip = to * clip;
                }
                painter.with_clip_rect(clip).add(shape);
            }
            ctx.request_repaint();
            true
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Area, Color32, RawInput, pos2};

    /// One frame, with a card over the page or without. Gives how wide it was drawn, how strong, and if more is asked.
    fn frame(ctx: &Context, time: f64, open: bool) -> (Option<(f32, u8)>, bool) {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0));
        let input = RawInput { screen_rect: Some(screen), time: Some(time), ..RawInput::default() };
        let output = ctx.run_ui(input, |ui| {
            if open {
                Area::new(Id::unique("card")).order(Order::Foreground).fixed_pos(pos2(50.0, 50.0)).show(
                    ui.ctx(),
                    |ui| {
                        let place = ui.allocate_space(vec2(100.0, 100.0)).1;
                        ui.painter().rect_filled(place, 0, Color32::WHITE);
                    },
                );
            }
        });
        let drawn = output.shapes.iter().find_map(|one| match &one.shape {
            Shape::Rect(one) => Some((one.rect.width(), one.fill.a())),
            _ => None,
        });
        let soon = output.viewport_output.values().any(|view| view.repaint_delay.is_zero());
        output.drop_without_applying_deltas();
        (drawn, soon)
    }

    fn page(still: bool) -> Context {
        let ctx = Context::default();
        ctx.add_plugin(Overs::default());
        ctx.all_styles_mut(|style| style.animation_time = SLIDE);
        hold(&ctx, still);
        for nth in 0..4 {
            frame(&ctx, f64::from(nth) * 0.01, false);
        }
        ctx
    }

    #[test]
    fn what_opens_grows_into_its_place_and_what_closes_fades_away() {
        let ctx = page(false);
        frame(&ctx, 1.0, true);
        let (coming, soon) = frame(&ctx, 1.02, true);
        let (wide, strong) = coming.unwrap();
        assert!(wide > 97.0 && wide < 99.9 && strong < 255 && soon, "{coming:?}");
        assert_eq!(frame(&ctx, 1.3, true).0, Some((100.0, 255)));
        frame(&ctx, 1.4, true);
        assert!(!frame(&ctx, 1.5, true).1, "it is there, and frames go on");
        frame(&ctx, 2.0, false);
        let (leaving, soon) = frame(&ctx, 2.03, false);
        let (wide, strong) = leaving.unwrap();
        assert!(wide < 100.0 && strong > 0 && strong < 255 && soon, "{leaving:?}");
        assert_eq!(frame(&ctx, 2.3, false).0, None);
        frame(&ctx, 2.4, false);
        assert!(!frame(&ctx, 2.5, false).1, "it is gone, and frames go on");
    }

    #[test]
    fn nothing_moves_for_who_asked_for_that() {
        let ctx = page(true);
        frame(&ctx, 1.0, true);
        assert_eq!(frame(&ctx, 1.01, true).0, Some((100.0, 255)));
        assert_eq!(frame(&ctx, 1.02, false).0, None);
        let id = Id::unique("fold");
        glide(&ctx, id, 0.0);
        assert_eq!(glide(&ctx, id, 1.0), 1.0);
    }

    #[test]
    fn what_is_full_is_so_at_once_for_who_asked_for_that() {
        let theme = crate::theme::Theme::plain(true, 0);
        let place = Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 6.0));
        let wide = |ctx: &Context, time, share| {
            let meter = |ui: &mut Ui| crate::popover::meter(ui, theme, place, share, Color32::WHITE, "Room");
            match drawn(ctx, time, meter).0.last() {
                Some(Shape::Rect(full)) => full.rect.width(),
                other => panic!("no bar, but {other:?}"),
            }
        };
        for (still, at_once) in [(false, false), (true, true)] {
            let ctx = page(still);
            wide(&ctx, 1.0, 0.0);
            assert_eq!(wide(&ctx, 1.02, 1.0) == 100.0, at_once);
            wide(&ctx, 1.2, 1.0);
            assert_eq!(wide(&ctx, 1.5, 1.0), 100.0);
        }
    }

    /// What is drawn at this moment, and whether more frames are asked for.
    fn drawn(ctx: &Context, time: f64, draw: impl Fn(&mut Ui)) -> (Vec<Shape>, bool) {
        let input = RawInput { time: Some(time), ..RawInput::default() };
        let output = ctx.run_ui(input, draw);
        let soon = output.viewport_output.values().any(|view| view.repaint_delay.is_zero());
        let shapes = output.shapes.iter().map(|one| one.shape.clone()).collect();
        output.drop_without_applying_deltas();
        (shapes, soon)
    }

    #[test]
    fn what_comes_in_the_page_rises_once_and_leaves_the_rest_alone() {
        let ctx = page(false);
        let square = |ui: &Ui, left| {
            ui.painter().rect_filled(Rect::from_min_size(pos2(left, 50.0), vec2(10.0, 10.0)), 0, Color32::WHITE);
        };
        let at = |time| {
            let (shapes, soon) = drawn(&ctx, time, |ui| {
                square(ui, 0.0);
                let since = entered(ui.ctx(), Id::unique("card"));
                arrive((ui.ctx(), ui.layer_id()), Arrival::SAID, since, || square(ui, 20.0));
            });
            let squares = shapes.iter().filter_map(|one| if let Shape::Rect(one) = one { Some(one) } else { None });
            (squares.map(|one| (one.rect.top(), one.fill.a())).collect::<Vec<_>>(), soon)
        };
        let (squares, soon) = at(1.0);
        assert_eq!(squares[0], (50.0, 255), "what was there moves too");
        assert!(squares[1].0 > 50.0 && squares[1].0 < 54.0 && squares[1].1 < 255 && soon, "{squares:?}");
        at(1.1);
        assert_eq!(at(1.3).0[1], (50.0, 255));
        assert!(!at(1.4).1, "it is there, and frames go on");
        // Out of sight for a while, it comes again.
        drawn(&ctx, 2.0, |_| {});
        assert!(at(2.1).0[1].1 < 255);
        hold(&ctx, true);
        assert_eq!(at(2.11).0[1], (50.0, 255), "it moves for who asked for no motion");
    }

    #[test]
    fn what_the_pointer_is_on_lights_up_and_goes_out() {
        let ctx = page(false);
        let id = Id::unique("button");
        let at = |time, on| {
            let value = std::cell::Cell::new(0.0);
            let soon = drawn(&ctx, time, |ui| value.set(light(ui.ctx(), id, on))).1;
            (value.get(), soon)
        };
        let known = || ctx.data(|data| data.get_temp::<Pointed>(pointed())).map_or(0, |all| all.len());
        assert_eq!((at(1.0, false).0, known()), (0.0, 0), "what nobody points at is remembered");
        let (first, soon) = at(1.1, true);
        assert!(first > 0.0 && first < 1.0 && soon, "{first}");
        assert_eq!(at(1.3, true).0, 1.0);
        assert!(!at(1.4, true).1, "it is lit, and frames go on");
        let (leaves, soon) = at(1.5, false);
        assert!(leaves > 0.0 && leaves < 1.0 && soon, "{leaves}");
        assert_eq!((at(1.7, false).0, known()), (0.0, 0));
        assert!(!at(1.8, false).1, "it went out, and frames go on");
        // One that goes away while it is lit is not when it comes back.
        at(2.0, true);
        drawn(&ctx, 2.3, |_| {});
        assert_eq!(at(2.4, false).0, 0.0);
        hold(&ctx, true);
        assert_eq!([at(3.0, true).0, at(3.01, false).0], [1.0, 0.0]);
    }

    #[test]
    fn a_colour_goes_to_another_and_begins_as_itself() {
        let ctx = page(false);
        let at = |time, to| {
            let value = std::cell::Cell::new(to);
            let soon = drawn(&ctx, time, |ui| value.set(tint(ui.ctx(), Id::unique("edge"), to, SLIDE))).1;
            (value.get(), soon)
        };
        assert_eq!(at(1.0, Color32::BLACK).0, Color32::BLACK);
        let (first, soon) = at(1.1, Color32::WHITE);
        assert!(first != Color32::BLACK && first != Color32::WHITE && soon, "{first:?}");
        assert_eq!(at(1.4, Color32::WHITE).0, Color32::WHITE);
        assert!(!at(1.5, Color32::WHITE).1, "it is there, and frames go on");
        drawn(&ctx, 2.0, |_| {});
        assert_eq!(at(2.1, Color32::BLACK).0, Color32::BLACK, "it goes on from what nobody saw");
    }

    #[test]
    fn a_curve_is_that_of_a_style_sheet() {
        // What `cubic-bezier(0.42, 0, 0.58, 1)` is in a browser.
        for (share, there) in [(0.0, 0.0), (0.25, 0.129), (0.5, 0.5), (0.75, 0.871), (1.0, 1.0)] {
            assert!((bezier([0.42, 0.0, 0.58, 1.0], share) - there).abs() < 0.002, "{share}");
        }
        assert!((bezier(CURVE, 0.3) - 0.688).abs() < 0.002);
    }
}
