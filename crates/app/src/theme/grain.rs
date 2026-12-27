//! The theme Grain: the dark one over a fade from light to black, with the grain of a film above it all. The values are
//! those of `packages/ui/src/styles/grain.css`, and of its noise in `grain/noise.rs`.

mod noise;

use super::{Theme, hex};
use egui::{Color32, Context, Id, LayerId, Mesh, Order, Pos2, Rect, Shape, TextureHandle, TextureOptions, Vec2};
use std::f32::consts::FRAC_PI_2;

/// `--grain-fade`: where each colour stands on the way from the first corner of the window to the last.
const FADE: [(f32, Color32); 4] =
    [(0.0, hex(0xd8_d8_de)), (0.28, hex(0x7a_7a_84)), (0.62, hex(0x2a_2a_31)), (1.0, hex(0x05_05_07))];
/// How much of its own colour each ground has, over the one below.
const FRAME: f32 = 0.7;
const CARD: f32 = 0.62;

/// What the window is made of: its floor, the pages laid on it, and the box a person writes in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ground {
    Frame,
    Page,
    Box,
}

/// Where a point stands on the way of the fade, whose lines are those of a gradient of 135 degrees.
fn way(all: Rect, at: Pos2) -> f32 {
    ((at.x - all.left() + at.y - all.top()) / (all.width() + all.height()).max(1.0)).clamp(0.0, 1.0)
}

/// The colour of the fade there.
fn fade(way: f32) -> Color32 {
    let next = FADE.iter().position(|(stop, _)| *stop >= way).unwrap_or(FADE.len() - 1).max(1);
    let [(from, one), (to, other)] = [FADE[next - 1], FADE[next]];
    one.lerp_to_gamma(other, (way - from) / (to - from))
}

impl Theme {
    /// The colour that this ground is made of.
    const fn made(&self, ground: Ground) -> Color32 {
        match ground {
            Ground::Frame => self.frame,
            Ground::Page => self.background,
            Ground::Box => self.surface_2,
        }
    }

    /// The colour that a ground shows at this point.
    pub fn seen(&self, ctx: &Context, ground: Ground, at: Pos2) -> Color32 {
        if self.grain { self.over(ground, way(ctx.content_rect(), at)) } else { self.made(ground) }
    }

    fn over(&self, ground: Ground, way: f32) -> Color32 {
        let mut seen = fade(way).lerp_to_gamma(self.frame, FRAME);
        for above in [Ground::Page, Ground::Box] {
            if above == ground || ground == Ground::Box {
                seen = seen.lerp_to_gamma(self.made(above), CARD);
            }
        }
        seen
    }

    /// Paints a ground. It hides what is under it, in this theme as in the others.
    pub fn ground(&self, ctx: &Context, ground: Ground, rect: Rect, round: u8) -> Shape {
        if !self.grain {
            return Shape::rect_filled(rect, round, self.made(ground));
        }
        let all = ctx.content_rect();
        let line = cut(&outline(rect, f32::from(round)), all);
        let mut mesh = Mesh::default();
        // Between two colours of the fade a triangle has the same lines as it does.
        for stops in FADE.windows(2) {
            let first = mesh.vertices.len() as u32;
            let between = line.iter().filter(|(_, _, way)| (stops[0].0..=stops[1].0).contains(way));
            between.for_each(|(at, _, way)| mesh.colored_vertex(*at, self.over(ground, *way)));
            let last = mesh.vertices.len() as u32;
            (first + 2..last).for_each(|next| mesh.add_triangle(first, next - 1, next));
        }
        // Its edge is as soft as that of a drawn one.
        let first = mesh.vertices.len() as u32;
        for (at, out, way) in &line {
            let color = self.over(ground, *way);
            mesh.colored_vertex(*at, color);
            mesh.colored_vertex(*at + *out / ctx.pixels_per_point(), Color32::TRANSPARENT);
        }
        let around = line.len() as u32 * 2;
        for side in (0..around).step_by(2) {
            let [here, next] = [first + side, first + (side + 2) % around];
            mesh.add_triangle(here, here + 1, next);
            mesh.add_triangle(here + 1, next, next + 1);
        }
        Shape::mesh(mesh)
    }

    /// The grain, above all that is drawn. Its one small picture is made the first time it is seen.
    pub fn grained(&self, ctx: &Context) {
        if !self.grain {
            return;
        }
        let id = Id::unique("grain");
        let tile = ctx.data(|data| data.get_temp::<TextureHandle>(id)).unwrap_or_else(|| {
            let tile = ctx.load_texture("grain", noise::tile(), TextureOptions::LINEAR_REPEAT);
            ctx.data_mut(|data| data.insert_temp(id, tile.clone()));
            tile
        });
        let all = ctx.content_rect();
        let mut mesh = Mesh::with_texture(tile.id());
        let uv = Rect::from_min_size(Pos2::ZERO, all.size() / noise::SIDE as f32);
        mesh.add_rect_with_uv(all, uv, Color32::WHITE);
        ctx.layer_painter(LayerId::new(Order::Debug, id)).add(mesh);
    }
}

/// The points around a rectangle with round corners, each with the way out of it.
fn outline(rect: Rect, round: f32) -> Vec<(Pos2, Vec2)> {
    const STEPS: u8 = 8;
    if round == 0.0 {
        let corners = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()];
        return corners.into_iter().map(|at| (at, Vec2::ZERO)).collect();
    }
    let inside = rect.shrink(round);
    let corners = [inside.right_bottom(), inside.left_bottom(), inside.left_top(), inside.right_top()];
    let turn = |(nth, corner): (usize, Pos2)| {
        (0..=STEPS).map(move |step| {
            let out = Vec2::angled((nth as f32 + f32::from(step) / f32::from(STEPS)) * FRAC_PI_2);
            (corner + out * round, out)
        })
    };
    corners.into_iter().enumerate().flat_map(turn).collect()
}

/// The same points, and those where the outline crosses a colour of the fade: each with how far it stands on its way.
fn cut(line: &[(Pos2, Vec2)], all: Rect) -> Vec<(Pos2, Vec2, f32)> {
    let mut points = Vec::with_capacity(line.len() + 4);
    for (nth, (at, out)) in line.iter().enumerate() {
        let (next, next_out) = line[(nth + 1) % line.len()];
        let (from, to) = (way(all, *at), way(all, next));
        points.push((*at, *out, from));
        let mut stops: Vec<_> = FADE[1..3].iter().map(|(stop, _)| *stop).collect();
        if to < from {
            stops.reverse();
        }
        for stop in stops.into_iter().filter(|stop| (from.min(to) < *stop) && (*stop < from.max(to))) {
            let part = (stop - from) / (to - from);
            points.push((at.lerp(next, part), (*out + (next_out - *out) * part), stop));
        }
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    #[test]
    fn the_fade_has_its_colours_where_the_style_sheet_puts_them() {
        assert_eq!(FADE.map(|(stop, _)| fade(stop)), FADE.map(|(_, color)| color));
        let all = Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0));
        assert_eq!([all.min, all.max, all.center()].map(|at| way(all, at)), [0.0, 1.0, 0.5]);
        // The light corner of the window, under the frame that has 70 % of its own colour.
        let theme = Theme { grain: true, ..*Theme::plain(true, super::super::ACCENT) };
        assert_eq!(theme.over(Ground::Frame, 0.0), Color32::from_rgb(67, 67, 71));
        assert_eq!(theme.over(Ground::Page, 1.0), Color32::from_rgb(12, 12, 15));
    }

    #[test]
    fn a_ground_is_cut_where_the_fade_turns() {
        let all = Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0));
        let line = cut(&outline(all, 0.0), all);
        assert_eq!(line.len(), 8, "four corners, and two lines that cross the window");
        for (stop, _) in &FADE[1..3] {
            assert_eq!(line.iter().filter(|(.., way)| way == stop).count(), 2);
        }
        let round = outline(Rect::from_min_size(pos2(10.0, 10.0), vec2(80.0, 40.0)), 12.0);
        assert!(round.iter().all(|(_, out)| (out.length() - 1.0).abs() < 1e-4));
    }
}
