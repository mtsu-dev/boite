//! Motion: what changed goes to its new place in a fraction of a second, and once it is there no frame is drawn.

use egui::{Context, Id, lerp};

/// How long a surface takes to open, to fold or to move.
pub const SLIDE: f32 = 0.26;

#[derive(Clone, Copy)]
struct Way {
    from: f32,
    to: f32,
    since: f64,
}

/// Where a value is on its way to `to`. The first time it is there at once.
pub fn glide(ctx: &Context, id: Id, to: f32) -> f32 {
    let now = ctx.input(|input| input.time);
    let known = ctx.data(|data| data.get_temp::<Way>(id));
    let mut way = known.unwrap_or(Way { from: to, to, since: f64::NEG_INFINITY });
    let at = |way: Way| {
        let share = ((now - way.since) as f32 / SLIDE).min(1.0);
        (lerp(way.from..=way.to, 1.0 - (1.0 - share).powi(5)), share)
    };
    if way.to != to {
        way = Way { from: at(way).0, to, since: now };
    }
    if known.is_none_or(|known| known.to != to) {
        ctx.data_mut(|data| data.insert_temp(id, way));
    }
    let (value, share) = at(way);
    if share < 1.0 {
        ctx.request_repaint();
    }
    value
}
