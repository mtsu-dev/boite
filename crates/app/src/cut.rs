//! What does not fit: a line ends with an ellipsis where it is cut, a list fades at its foot and a page at its head.

use crate::theme::{Ground, Theme};
use egui::{
    Color32, Galley, Mesh, Rect, Shape, Ui, pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};
use std::sync::Arc;

/// How far the foot of a list takes to fade.
const FOOT: f32 = 34.0;
/// And the top of a page that was scrolled.
const HEAD: f32 = 30.0;

/// Draws a line in its place, cut where the room ends. Says whether all of it is seen.
pub fn line(ui: &Ui, galley: Arc<Galley>, place: Rect) -> bool {
    draw(ui, galley, place, inside)
}

/// The same, which ends on the last whole word: cut inside one, "contacts page" reads "contacts p".
pub fn title(ui: &Ui, galley: Arc<Galley>, place: Rect) -> bool {
    draw(ui, galley, place, between)
}

fn draw(ui: &Ui, galley: Arc<Galley>, place: Rect, cut: fn(&Ui, &Galley, f32) -> Arc<Galley>) -> bool {
    let at = pos2(place.left(), place.center().y - galley.size().y / 2.0);
    if galley.size().x <= place.width() + 1.0 {
        ui.painter().galley(at, galley, Color32::PLACEHOLDER);
        return true;
    }
    let short = cut(ui, &galley, place.width());
    let room = place.expand2(vec2(1.0, 0.0));
    ui.painter().with_clip_rect(ui.clip_rect().intersect(room)).galley(at, short, Color32::PLACEHOLDER);
    false
}

/// The line, cut at any letter.
fn inside(ui: &Ui, galley: &Galley, wide: f32) -> Arc<Galley> {
    let mut job = LayoutJob::clone(&galley.job);
    job.wrap = TextWrapping::truncate_at_width(wide);
    ui.fonts_mut(|fonts| fonts.layout_job(job))
}

/// The line, cut after a word. One whose next word is too long for any line is cut inside that word.
fn between(ui: &Ui, galley: &Galley, wide: f32) -> Arc<Galley> {
    let (short, text) = (inside(ui, galley, wide), galley.text());
    let seen = short.rows.first().map_or(0, |row| row.glyphs.len().saturating_sub(1));
    let (seen, left) = text.split_at(text.char_indices().nth(seen).map_or(text.len(), |(at, _)| at));
    let whole = left.starts_with(char::is_whitespace);
    let words = if whole { seen } else { seen.trim_end_matches(|sign: char| !sign.is_whitespace()) };
    let next = text[words.len()..].split_whitespace().next().unwrap_or_default();
    let words = words.trim_end_matches(|sign: char| sign.is_whitespace() || ",;:.(-".contains(sign));
    let written = |text: String| {
        let format = galley.job.sections.first().map_or_else(Default::default, |section| section.format.clone());
        ui.fonts_mut(|fonts| fonts.layout_job(LayoutJob::single_section(text, format)))
    };
    if words.is_empty() || written(next.into()).size().x > wide { short } else { written(format!("{words}\u{2026}")) }
}

/// The end of a list that goes on below.
pub fn foot(ui: &Ui, list: Rect, ground: Color32) {
    let foot = Rect::from_min_max(pos2(list.left(), list.bottom() - FOOT), list.max);
    let theme = Theme::of(ui.ctx());
    let seen = |at| if ground == theme.frame { theme.seen(ui.ctx(), Ground::Frame, at) } else { ground };
    let [left, right] = [foot.left_bottom(), foot.right_bottom()].map(seen);
    veil(ui, foot, [Color32::TRANSPARENT, Color32::TRANSPARENT, left, right]);
}

/// The top of a page that was scrolled by this much: what goes on above it fades in its first line.
pub fn head(ui: &Ui, page: Rect, by: f32) {
    let shown = (by / HEAD).clamp(0.0, 1.0);
    if shown == 0.0 {
        return;
    }
    let theme = Theme::of(ui.ctx());
    let half = page.top() + HEAD / 2.0;
    let ink = |at, alpha: f32| theme.seen(ui.ctx(), Ground::Page, at).gamma_multiply(alpha * shown);
    for (top, bottom, over, under) in [(page.top(), half, 1.0, 0.45), (half, page.top() + HEAD, 0.45, 0.0)] {
        let band = Rect::from_x_y_ranges(page.x_range(), top..=bottom);
        let above = [ink(band.left_top(), over), ink(band.right_top(), over)];
        veil(ui, band, [above[0], above[1], ink(band.left_bottom(), under), ink(band.right_bottom(), under)]);
    }
}

/// A colour for each corner: the two above, then the two below.
pub fn veil(ui: &Ui, rect: Rect, colors: [Color32; 4]) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, FontId, RawInput};

    /// What is read of a line in the room of so many of its letters.
    fn read(text: &str, letters: f32, cut: fn(&Ui, &Galley, f32) -> Arc<Galley>) -> String {
        let mut read = String::new();
        let mut frame = Context::default().run_ui(RawInput::default(), |ui| {
            let job = LayoutJob::simple_singleline(text.into(), FontId::monospace(10.0), Color32::WHITE);
            let whole = ui.fonts_mut(|fonts| fonts.layout_job(job));
            let wide = whole.size().x / text.len() as f32 * letters;
            let short = cut(ui, &whole, wide);
            // Letters stand on whole pixels, and the room is taken for half a pixel more.
            assert!(short.size().x <= wide + 1.5, "{text} takes {} of {wide}", short.size().x);
            read = short.rows.iter().flat_map(|row| row.glyphs.iter().map(|glyph| glyph.chr)).collect();
        });
        frame.textures_delta.clear();
        read
    }

    #[test]
    fn a_title_ends_on_a_whole_word_and_a_line_where_the_room_ends() {
        let title = "Draw the map of the stations";
        assert_eq!(read(title, 22.9, inside), "Draw the map of the st\u{2026}");
        assert_eq!(read(title, 22.9, between), "Draw the map of the\u{2026}");
        assert_eq!(read(title, 12.9, between), "Draw the map\u{2026}", "a word that just fits is kept");
        assert_eq!(read("Two, three", 6.9, between), "Two\u{2026}", "no sign is left before the ellipsis");
        let long = "Echo: anaverylongwordthatnolinecanhold";
        assert_eq!(read(long, 18.9, between), "Echo: anaverylongw\u{2026}", "a word no line can hold");
        assert_eq!(read("Averylongword", 5.9, between), "Avery\u{2026}", "nor is a first word left out");
    }
}
