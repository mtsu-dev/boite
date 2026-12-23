//! What does not fit fades out where it is cut: a line at its end, a list at its foot.

use egui::{Color32, Galley, Mesh, Rect, Shape, Ui, pos2};
use std::sync::Arc;

/// How far the end of a line and the foot of a list take to fade.
const LINE: f32 = 22.0;
const FOOT: f32 = 34.0;

/// Draws a line in its place, on a ground of this colour. Says whether all of it is seen.
pub fn line(ui: &Ui, galley: Arc<Galley>, place: Rect, ground: Color32) -> bool {
    let at = pos2(place.left(), place.center().y - galley.size().y / 2.0);
    let fits = galley.size().x <= place.width() + 1.0;
    let clip = if fits { ui.clip_rect() } else { ui.clip_rect().intersect(place) };
    ui.painter().with_clip_rect(clip).galley(at, galley, Color32::PLACEHOLDER);
    if !fits {
        let end = Rect::from_min_max(pos2(place.right() - LINE, place.top()), place.max);
        veil(ui, end, [Color32::TRANSPARENT, ground, Color32::TRANSPARENT, ground]);
    }
    fits
}

/// The end of a list that goes on below.
pub fn foot(ui: &Ui, list: Rect, ground: Color32) {
    let foot = Rect::from_min_max(pos2(list.left(), list.bottom() - FOOT), list.max);
    veil(ui, foot, [Color32::TRANSPARENT, Color32::TRANSPARENT, ground, ground]);
}

/// A colour for each corner: the two above, then the two below.
fn veil(ui: &Ui, rect: Rect, colors: [Color32; 4]) {
    let mut mesh = Mesh::default();
    for (corner, color) in
        [rect.left_top(), rect.right_top(), rect.left_bottom(), rect.right_bottom()].iter().zip(colors)
    {
        mesh.colored_vertex(*corner, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    ui.painter().add(Shape::mesh(mesh));
}
