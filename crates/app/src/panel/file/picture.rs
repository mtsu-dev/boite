//! The picture a file is: whole at first, then as large as the wheel, the buttons and the pointer make it.

use crate::{
    app::View,
    pictures::{
        self,
        shapes::{self, Near, Size},
    },
    sheet::{icon_button, meta, ring},
    texts::{Text, UNSEEN, ZOOM_IN, ZOOM_OUT},
    theme::icon,
    words::Words,
    zoom,
};
use egui::{
    Align2, Color32, ColorImage, CornerRadius, CursorIcon, EventFilter, Id, Key, Modifiers, Pos2, Rect, Role, Sense,
    TextureHandle, TextureOptions, Ui, Vec2, WidgetInfo, pos2, vec2,
};
use image::ImageReader;
use std::io::Cursor;

pub const FIT: Text = Text("Fit", "Ajuster");
const PICTURE: Text = Text("The picture of this file", "L'image de ce fichier");
const STEP: f32 = 1.25;
const SCALES: std::ops::RangeInclusive<f32> = 0.1..=20.0;
/// Its longest side here. A larger one is read at this size.
const LARGEST: u32 = 4096;
/// How far an arrow of the keyboard moves it.
const MOVE: f32 = 48.0;
/// How much room its buttons take.
pub const ACTS: f32 = 168.0;
/// The side of a square of the board that is under it.
const SQUARE: f32 = 8.0;

#[derive(Default)]
pub struct Picture {
    came: Option<ColorImage>,
    shown: Option<TextureHandle>,
    /// Two squares by two, which tell what can be seen through from what is white.
    board: Option<TextureHandle>,
    /// What is drawn again of shapes, which can be shown larger than they are.
    near: Option<Near>,
    /// Its true one, in pixels.
    pub size: Option<Vec2>,
    is_unread: bool,
    /// Its scale and how far its middle is from that of the surface, once a person chose them.
    place: Option<(f32, Vec2)>,
    /// The scale that shows it whole.
    fit: f32,
}

/// The pixels of a file and how many it has, read away from the frame, and what draws it nearer when it is of shapes.
pub fn read(bytes: Vec<u8>) -> Option<(ColorImage, Vec2, Option<Near>)> {
    if shapes::is(&bytes) {
        let shapes = bytes.into();
        let image = shapes::draw(&shapes, Size::Side(pictures::DRAWN))?;
        let size = image.source_size();
        return Some((image, size, Some(Near::new(shapes))));
    }
    let (wide, tall) = ImageReader::new(Cursor::new(&bytes)).with_guessed_format().ok()?.into_dimensions().ok()?;
    Some((pictures::read(&bytes, LARGEST)?, vec2(wide as f32, tall as f32), None))
}

/// A scale as it is read.
pub fn percent(words: &Words, scale: f32) -> String {
    let share = (scale * 100.0).round();
    words.either(format!("{share}%"), format!("{share}\u{a0}%"))
}

impl Picture {
    pub fn came(&mut self, found: Option<(ColorImage, Vec2, Option<Near>)>) {
        self.is_unread = found.is_none();
        (self.came, self.size, self.near) = match found {
            Some((image, size, near)) => (Some(image), Some(size), near),
            None => (None, None, None),
        };
    }

    fn scale(&self) -> f32 {
        self.place.map_or(self.fit, |(scale, _)| scale)
    }

    /// Another scale, with what is at this place, from the middle, staying where it is.
    fn zoom(&mut self, by: f32, at: Vec2) {
        let (from, off) = self.place.unwrap_or((self.fit, Vec2::ZERO));
        let to = (from * by).clamp(*SCALES.start(), *SCALES.end());
        self.place = Some((to, at + (off - at) * (to / from)));
    }

    /// Smaller, how large, larger, whole, and each of its pixels as one. Before this end.
    pub fn acts(&mut self, ui: &mut Ui, view: &View, right: f32, middle: f32) {
        let (set, words) = (view.set, view.set.words);
        let at = |nth: f32| pos2(right - 32.0 - nth * 32.0, middle);
        if icon_button(ui, set, at(0.0), icon::FIT, 14.0, "1:1", true) {
            self.zoom(1.0 / self.scale(), Vec2::ZERO);
        }
        if icon_button(ui, set, at(1.0), icon::LARGER, 14.0, words.say(FIT), true) {
            self.place = None;
        }
        if icon_button(ui, set, at(2.0), icon::PLUS, 14.0, words.say(ZOOM_IN), true) {
            self.zoom(STEP, Vec2::ZERO);
        }
        let percent = meta(set, percent(words, self.scale()), set.theme.muted);
        let place = Align2::CENTER_CENTER.anchor_size(at(3.1), percent.size());
        ui.painter().galley(place.min, percent, set.theme.muted);
        if icon_button(ui, set, at(4.2), icon::MINUS, 14.0, words.say(ZOOM_OUT), true) {
            self.zoom(1.0 / STEP, Vec2::ZERO);
        }
    }

    pub fn show(&mut self, ui: &mut Ui, view: &View) {
        if let Some(picture) = self.came.take() {
            self.shown = Some(ui.ctx().load_texture("file", picture, TextureOptions::LINEAR));
        }
        let room = ui.max_rect();
        let (Some(shown), Some(size)) = (self.shown.clone(), self.size) else {
            if self.is_unread {
                super::say(ui, view.set.words.say(UNSEEN), view.set.theme.muted);
            }
            return;
        };
        // One smaller than the room stays at its size: larger, it is only a blur. Shapes are not.
        let most = if self.near.is_some() { *SCALES.end() } else { 1.0 };
        self.fit = (room.size() / size).min_elem().clamp(*SCALES.start(), most);
        let held = ui.interact(room, ui.scope_id().with("picture"), Sense::click_and_drag());
        held.widget_info(|| WidgetInfo::labeled(Role::Image, true, view.set.words.say(PICTURE)));
        if held.dragged() {
            self.pull(held.drag_delta());
        }
        if held.double_clicked() {
            self.place = if self.place.is_some() { None } else { Some((1.0, Vec2::ZERO)) };
        }
        if held.has_focus() {
            ring(ui, room.shrink(2.0), view.set.theme);
            self.keys(ui, held.id);
        }
        if let Some(at) = held.hover_pos() {
            zoom::Own::Wheel.keep(ui.ctx());
            ui.set_cursor_icon(if held.dragged() { CursorIcon::Grabbing } else { CursorIcon::Grab });
            let (turned, pinched) = ui.input(|input| (input.smooth_scroll_delta().y, input.zoom_delta()));
            if turned != 0.0 || pinched != 1.0 {
                self.zoom(pinched * 0.999_f32.powf(-turned), at - room.center());
            }
        }
        let (scale, off) = self.place.unwrap_or((self.fit, Vec2::ZERO));
        let place = Rect::from_center_size(room.center() + off, size * scale);
        let painter = ui.painter().with_clip_rect(room.intersect(ui.clip_rect()));
        let board = self.board.get_or_insert_with(|| {
            let (none, square) = (Color32::TRANSPARENT, Color32::WHITE);
            let squares = ColorImage::new([2, 2], vec![none, square, square, none]);
            ui.ctx().load_texture("board", squares, TextureOptions::NEAREST_REPEAT)
        });
        let theme = view.set.theme;
        painter.rect_filled(room, 0, theme.surface_2);
        let squares = Rect::from_min_size(Pos2::ZERO, room.size() / (2.0 * SQUARE));
        painter.image(board.id(), room, squares, theme.surface_3);
        if let Some(near) = &mut self.near {
            return near.paint(&painter, &shown, place, CornerRadius::ZERO);
        }
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        painter.image(shown.id(), place, whole, Color32::WHITE);
    }

    fn pull(&mut self, by: Vec2) {
        let (scale, off) = self.place.unwrap_or((self.fit, Vec2::ZERO));
        self.place = Some((scale, off + by));
    }

    /// The same by the keyboard: the arrows move it, plus and minus change its scale, zero shows it whole.
    fn keys(&mut self, ui: &Ui, id: Id) {
        let filter = EventFilter { horizontal_arrows: true, vertical_arrows: true, ..EventFilter::default() };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
        let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        let ways = [
            (Key::ArrowLeft, vec2(MOVE, 0.0)),
            (Key::ArrowRight, vec2(-MOVE, 0.0)),
            (Key::ArrowUp, vec2(0.0, MOVE)),
            (Key::ArrowDown, vec2(0.0, -MOVE)),
        ];
        ways.into_iter().filter(|(key, _)| pressed(*key)).for_each(|(_, by)| self.pull(by));
        if pressed(Key::Plus) || pressed(Key::Equals) {
            self.zoom(STEP, Vec2::ZERO);
        }
        if pressed(Key::Minus) {
            self.zoom(1.0 / STEP, Vec2::ZERO);
        }
        if pressed(Key::Num0) {
            self.place = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_under_the_pointer_stays_there() {
        let mut picture = Picture { fit: 0.5, ..Picture::default() };
        let at = vec2(100.0, -40.0);
        // From the middle of the picture, in its own pixels.
        let under = |picture: &Picture| {
            let (scale, off) = picture.place.unwrap_or((picture.fit, Vec2::ZERO));
            (at - off) / scale
        };
        let before = under(&picture);
        for by in [1.25, 1.25, 0.3, 4.0] {
            picture.zoom(by, at);
            assert!((under(&picture) - before).length() < 0.01, "{:?}", picture.place);
        }
        picture.zoom(1000.0, at);
        assert_eq!(picture.scale(), 20.0);
    }
}
