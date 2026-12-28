//! What a frame looks like without a graphics card: the colour at some points of the window, from the triangles it is
//! given. Letters and pictures are not looked at, only what is under them.

use super::Window;
use egui::{Color32, Pos2, TextureId, epaint::Primitive, pos2};

/// So many points across and down.
const POINTS: [u8; 2] = [7, 5];

/// The colours of one frame, with nothing where nobody painted.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Seen {
    inks: Vec<Color32>,
    /// Whether the window is light, where nothing as large as itself is black.
    by_day: bool,
}

impl Seen {
    pub(super) fn of(window: &Window) -> Self {
        let output = window.harness.output();
        let size = window.harness.ctx.input(|input| input.viewport_rect()).size();
        let points: Vec<Pos2> = (0..POINTS[1])
            .flat_map(|down| (0..POINTS[0]).map(move |across| [across, down]))
            .map(|[across, down]| {
                // Off the middle of a line, where two triangles meet.
                let at = |nth: u8, all: u8, side: f32| (f32::from(nth) + 0.47) / f32::from(all) * side;
                pos2(at(across, POINTS[0], size.x), at(down, POINTS[1], size.y))
            })
            .collect();
        let mut seen = vec![Color32::TRANSPARENT; points.len()];
        for one in window.harness.ctx.tessellate(output.shapes.clone(), output.pixels_per_point) {
            let Primitive::Mesh(mesh) = one.primitive else { continue };
            if mesh.texture_id != TextureId::default() {
                continue;
            }
            for (point, seen) in points.iter().zip(&mut seen).filter(|(point, _)| one.clip_rect.contains(**point)) {
                for corners in mesh.triangles() {
                    let corners = corners.map(|nth| mesh.vertices[nth as usize]);
                    // A letter is a part of the atlas, and all the rest its first point.
                    if corners.iter().any(|corner| corner.uv != Pos2::ZERO) {
                        continue;
                    }
                    if let Some(shares) = shares(corners.map(|corner| corner.pos), *point) {
                        *seen = seen.blend(mixed(corners.map(|corner| corner.color), shares));
                    }
                }
            }
        }
        Self { inks: seen, by_day: window.harness.ctx.theme() == egui::Theme::Light }
    }

    /// Whether somebody painted all of it, and with something else than black.
    pub(super) fn is_whole(&self) -> bool {
        let dark = |ink: &Color32| ink.r().max(ink.g()).max(ink.b()) < 40;
        self.inks.iter().all(|ink| ink.a() >= 250) && !(self.by_day && self.inks.iter().all(dark))
    }

    /// How much of it is another colour than there.
    pub(super) fn apart(&self, other: &Self) -> f32 {
        let far = |(one, two): &(&Color32, &Color32)| {
            one.to_array().iter().zip(two.to_array()).any(|(one, two)| one.abs_diff(two) > 24)
        };
        self.inks.iter().zip(&other.inks).filter(far).count() as f32 / self.inks.len() as f32
    }
}

/// How much of each corner is there, when the point is inside.
fn shares([a, b, c]: [Pos2; 3], at: Pos2) -> Option<[f32; 3]> {
    let turn = |one: Pos2, two: Pos2, at: Pos2| (two.x - one.x) * (at.y - one.y) - (two.y - one.y) * (at.x - one.x);
    let all = turn(a, b, c);
    let shares = [turn(b, c, at) / all, turn(c, a, at) / all, turn(a, b, at) / all];
    (all != 0.0 && shares.iter().all(|share| *share >= 0.0)).then_some(shares)
}

fn mixed(inks: [Color32; 3], shares: [f32; 3]) -> Color32 {
    let part = |of: fn(&Color32) -> u8| inks.iter().zip(shares).map(|(ink, share)| f32::from(of(ink)) * share).sum();
    let [r, g, b, a]: [f32; 4] = [part(Color32::r), part(Color32::g), part(Color32::b), part(Color32::a)];
    let round = |value: f32| value.round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_premultiplied(round(r), round(g), round(b), round(a))
}
