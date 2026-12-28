//! The ground of the letters that are lit.
//!
//! From `text_selection/visuals.rs` of egui 0.38, under MIT OR Apache-2.0. That one gives the letters another colour
//! too: here a link stays that of a link, as on a page of the web.

use egui::{Color32, Galley, Rect, pos2, text::CCursor};
use std::sync::Arc;

pub fn light(galley: &mut Arc<Galley>, color: Color32, (first, last): (usize, usize)) {
    let min = galley.layout_from_cursor(CCursor { prefer_next_row: true, ..CCursor::new(first) });
    let max = galley.layout_from_cursor(CCursor { prefer_next_row: false, ..CCursor::new(last) });
    let galley = Arc::make_mut(galley);
    for nth in min.row..=max.row {
        let Some(placed) = galley.rows.get_mut(nth) else { return };
        // The end of a line is lit too.
        let more = if placed.ends_with_newline { placed.row.height() * 0.5 } else { 0.0 };
        let row = Arc::make_mut(&mut placed.row);
        let left = if nth == min.row { row.x_offset(min.column) } else { 0.0 };
        let right = if nth == max.row { row.x_offset(max.column) } else { row.size.x + more };
        let mesh = &mut row.visuals.mesh;
        let count = mesh.indices.len();
        mesh.add_colored_rect(Rect::from_min_max(pos2(left, 0.0), pos2(right, row.size.y)), color);
        // Over the grounds of the row, and under its letters.
        let added = mesh.indices.len() - count;
        mesh.indices[row.visuals.glyph_index_start..].rotate_right(added);
        row.visuals.mesh_bounds = mesh.calc_bounds();
    }
}
