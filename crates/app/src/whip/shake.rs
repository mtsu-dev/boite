//! The hit of a crack: the window itself shakes, or all that is in it where a window cannot be moved.

use egui::{Context, LayerId, Pos2, Vec2, ViewportCommand, emath::TSTransform, vec2};
use std::time::Duration;

/// Where it goes from where it was, one after the other.
const PATH: [Vec2; 7] = [
    vec2(-12.0, 3.0),
    vec2(10.0, -3.0),
    vec2(-8.0, 2.0),
    vec2(6.0, -2.0),
    vec2(-4.0, 1.0),
    vec2(2.0, -1.0),
    vec2(0.0, 0.0),
];
/// How long it is at each, in seconds.
const EACH: f64 = 0.04;
/// Some desktops say yes to a move and leave the window where it is: by then it is known.
const KNOWN: usize = 2;

pub struct Shake {
    began: f64,
    /// Where the window was, when it is the window that moves, and whether it ever did.
    window: Option<(Pos2, bool)>,
    told: Option<usize>,
}

impl Shake {
    pub fn new(ctx: &Context) -> Self {
        Self { began: ctx.input(|input| input.time), window: place(ctx).map(|at| (at, false)), told: None }
    }

    /// Goes on with it, over what is drawn by now. Says whether there is more.
    pub fn show(&mut self, ctx: &Context) -> bool {
        let now = ctx.input(|input| input.time);
        let part = (now - self.began) / EACH;
        let Some((origin, moved)) = &mut self.window else { return self.inside(ctx, part) };
        let Some(at) = place(ctx) else {
            // Made as large as the screen meanwhile: it stays so.
            return false;
        };
        *moved |= (at - *origin).length() > 0.5;
        let nth = part as usize;
        if nth >= KNOWN && !*moved {
            (self.window, self.began) = (None, now);
            return self.inside(ctx, 0.0);
        }
        if self.told != Some(nth) {
            let by = PATH.get(nth).copied().unwrap_or_default() / ctx.zoom_factor();
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(*origin + by));
            self.told = Some(nth);
        }
        let left = (nth + 1) as f64 * EACH - (now - self.began);
        ctx.request_repaint_after(Duration::from_secs_f64(left.max(0.0)));
        nth < PATH.len()
    }

    /// Moves what is drawn, from one place to the next.
    fn inside(&self, ctx: &Context, part: f64) -> bool {
        let long = PATH.len() as f64;
        if part >= long {
            return false;
        }
        let by = at(part / long);
        let layers: Vec<_> = ctx.memory(|memory| memory.layer_ids().collect());
        let ground = Some(LayerId::background()).filter(|ground| !layers.contains(ground));
        for layer in layers.into_iter().chain(ground) {
            ctx.transform_layer_shapes(layer, TSTransform::from_translation(by));
        }
        ctx.request_repaint();
        true
    }
}

/// Where all of it is once this much of the time passed. It is quick at first.
fn at(part: f64) -> Vec2 {
    let along = (1.0 - (1.0 - part).powi(2)) * PATH.len() as f64;
    let place = |nth: usize| nth.checked_sub(1).map_or(Vec2::ZERO, |nth| PATH[nth.min(PATH.len() - 1)]);
    let (nth, rest) = (along as usize, along.fract() as f32);
    place(nth) + (place(nth + 1) - place(nth)) * rest
}

/// Where the window is, when it can go elsewhere.
fn place(ctx: &Context) -> Option<Pos2> {
    ctx.input(|input| {
        let window = input.viewport();
        let is_whole = window.maximized == Some(true) || window.fullscreen == Some(true);
        window.outer_rect.map(|place| place.min).filter(|_| !is_whole)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_comes_back_to_where_it_was() {
        assert_eq!((at(0.0), at(1.0)), (Vec2::ZERO, Vec2::ZERO));
        assert!((0..100).any(|nth| at(f64::from(nth) / 100.0).x < -8.0));
        assert!(EACH * (PATH.len() as f64) < 0.3);
    }
}
