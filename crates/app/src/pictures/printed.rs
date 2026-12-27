//! A diagram as a picture, for the clipboard and for a file: it is drawn larger than on screen, by the processor, so that
//! nothing of the window is in it.

use super::{LARGE, named};
use crate::{link::Link, markdown::chart, sheet::Setter, shown, store::News};
use egui::{
    Color32, ColorImage, Id, LayerId, Mesh, Order, Painter, Pos2, Rect, Vec2,
    epaint::{Primitive, Vertex},
};
use image::{ImageFormat, RgbaImage};
use std::io::Cursor;

/// How large it is beside the screen, unless it would be longer than any picture.
const TIMES: f32 = 2.0;
/// The ground around it.
const EDGE: f32 = 24.0;

/// Draws it, and gives it to the clipboard or to the downloads.
pub fn take(set: &Setter, link: &Link, source: &str, name: String, saves: bool) -> Option<()> {
    let near = set.ctx.pixels_per_point();
    let made = chart::sized(set, source, 1.0).ok()?.size + Vec2::splat(EDGE * 2.0);
    let scale = TIMES.min(LARGE as f32 / (made.max_elem() * near));
    let sheet = chart::sized(set, source, scale).ok()?;
    let edge = EDGE * scale;
    let layer = LayerId::new(Order::Background, Id::unique("printed"));
    let whole = Rect::from_min_size(Pos2::ZERO, sheet.size + Vec2::splat(edge * 2.0));
    sheet.paint(&Painter::new(set.ctx.clone(), layer, whole), Pos2::ZERO + Vec2::splat(edge));
    // What was painted there is for this picture alone.
    let shapes = set.ctx.graphics_mut(|all| std::mem::take(all.entry(layer)));
    let parts = set.ctx.tessellate(shapes.all_entries().cloned().collect(), near);
    let letters = set.ctx.fonts(|fonts| fonts.image());
    let (size, ground) = ((whole.size() * near).ceil(), set.theme.code);
    link.aside(move || {
        let mut image = ColorImage::filled([size.x as usize, size.y as usize], ground);
        for part in parts {
            if let Primitive::Mesh(mesh) = part.primitive {
                print(&mut image, &mesh, &letters, near);
            }
        }
        News::Taken(if saves { save(&image, &name).map(|()| None) } else { Ok(Some(image)) })
    });
    Some(())
}

fn save(image: &ColorImage, name: &str) -> Result<(), String> {
    let [width, height] = image.resolution().map(|side| side as u32);
    let colours = image.pixels().iter().flat_map(Color32::to_srgba_unmultiplied).collect();
    let mut bytes = Cursor::new(Vec::new());
    RgbaImage::from_raw(width, height, colours)
        .ok_or("the picture has no size")?
        .write_to(&mut bytes, ImageFormat::Png)
        .map_err(|error| error.to_string())?;
    let bytes = bytes.into_inner();
    shown::put(&named(name, &bytes), &bytes).map(drop).map_err(|error| error.to_string())
}

/// Puts the triangles of a mesh over what is there, as a graphics card does.
fn print(image: &mut ColorImage, mesh: &Mesh, letters: &ColorImage, near: f32) {
    for three in mesh.indices.as_chunks::<3>().0 {
        let mut corners = three.map(|at| mesh.vertices[at as usize]);
        corners.iter_mut().for_each(|corner| corner.pos = (corner.pos.to_vec2() * near).to_pos2());
        triangle(image, corners, letters);
    }
}

fn triangle(image: &mut ColorImage, mut corners: [Vertex; 3], letters: &ColorImage) {
    let side = |a: Pos2, b: Pos2, at: Pos2| (b - a).x * (at - a).y - (b - a).y * (at - a).x;
    let area = side(corners[0].pos, corners[1].pos, corners[2].pos);
    if area == 0.0 {
        return;
    }
    if area < 0.0 {
        corners.swap(1, 2);
    }
    let [a, b, c] = corners;
    let edges = [(b.pos, c.pos), (c.pos, a.pos), (a.pos, b.pos)];
    // A point on the edge of two triangles is of one of them.
    let owns = |(from, to): (Pos2, Pos2)| to.y < from.y || to.y == from.y && to.x > from.x;
    let place = Rect::from_points(&corners.map(|corner| corner.pos));
    let [width, height] = image.resolution();
    let within = |at: f32, most: usize| (at.max(0.0) as usize).min(most);
    for y in within(place.top(), height)..within(place.bottom().ceil(), height) {
        for x in within(place.left(), width)..within(place.right().ceil(), width) {
            let at = Pos2::new(x as f32 + 0.5, y as f32 + 0.5);
            let far = edges.map(|(from, to)| side(from, to, at));
            if far.iter().zip(edges).any(|(far, edge)| *far < 0.0 || *far == 0.0 && !owns(edge)) {
                continue;
            }
            let share = far.map(|far| far / area.abs());
            let mix = |of: &dyn Fn(&Vertex) -> f32| -> f32 {
                corners.iter().zip(share).map(|(corner, share)| of(corner) * share).sum()
            };
            let tint = [0, 1, 2, 3].map(|part| mix(&|corner: &Vertex| f32::from(corner.color.to_array()[part])));
            let ink = seen(letters, mix(&|corner: &Vertex| corner.uv.x), mix(&|corner: &Vertex| corner.uv.y), tint);
            let under = &mut image.pixels_mut()[y * width + x];
            let left = 1.0 - ink[3] / 255.0;
            let [red, green, blue, alpha] = under.to_array();
            let over = [(red, ink[0]), (green, ink[1]), (blue, ink[2]), (alpha, ink[3])];
            let [red, green, blue, alpha] = over.map(|(under, ink)| (f32::from(under) * left + ink).round() as u8);
            *under = Color32::from_rgba_premultiplied(red, green, blue, alpha);
        }
    }
}

/// The colour of a letter there, between the four points around, in that tint.
fn seen(letters: &ColorImage, across: f32, down: f32, tint: [f32; 4]) -> [f32; 4] {
    let [width, height] = letters.resolution();
    let (x, y) = (across * width as f32 - 0.5, down * height as f32 - 0.5);
    let of = |at: f32, most: usize| (at.max(0.0) as usize).min(most - 1);
    let (right, low) = (x - x.floor(), y - y.floor());
    let mut found = [0.0; 4];
    for (x, y, share) in [
        (x.floor(), y.floor(), (1.0 - right) * (1.0 - low)),
        (x.floor() + 1.0, y.floor(), right * (1.0 - low)),
        (x.floor(), y.floor() + 1.0, (1.0 - right) * low),
        (x.floor() + 1.0, y.floor() + 1.0, right * low),
    ] {
        let colour = letters.pixels()[of(y, height) * width + of(x, width)].to_array();
        found.iter_mut().zip(colour).for_each(|(found, part)| *found += f32::from(part) / 255.0 * share);
    }
    [0, 1, 2, 3].map(|part| found[part] * tint[part])
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    #[test]
    fn two_triangles_cover_each_point_once() {
        let mut image = ColorImage::filled([4, 4], Color32::BLACK);
        let letters = ColorImage::filled([2, 2], Color32::WHITE);
        let mut mesh = Mesh::default();
        mesh.add_colored_rect(Rect::from_min_max(pos2(0.5, 0.5), pos2(1.5, 1.5)), Color32::from_white_alpha(128));
        print(&mut image, &mesh, &letters, 2.0);
        let greys: Vec<_> = image.pixels().iter().map(|point| point.r()).collect();
        assert_eq!(greys, [[0, 0, 0, 0], [0, 128, 128, 0], [0, 128, 128, 0], [0, 0, 0, 0]].concat());
    }
}
