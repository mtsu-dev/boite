//! An edge of a part of the window that a person pulls, with the pointer or with the arrows.

use crate::theme::{RADIUS_LG, Theme};
use egui::{CursorIcon, Id, Key, Modifiers, Rect, Role, Sense, Ui, Vec2, WidgetInfo, vec2};

/// How much larger it makes the part after it.
pub struct Pull {
    pub by: f32,
    /// Two clicks: it goes back to where it begins.
    pub back: bool,
    /// It stays where it is now.
    pub done: bool,
}

/// The part is on the right of an upright edge, and under a flat one.
pub fn pull(ui: &Ui, theme: &Theme, id: Id, grip: Rect, name: &str) -> Pull {
    let held = ui.interact(grip, id, Sense::click_and_drag());
    held.widget_info(|| WidgetInfo::labeled(Role::Splitter, true, name));
    let inset = RADIUS_LG as f32;
    let (keys, cursor, line, along) = if grip.height() > grip.width() {
        ([Key::ArrowLeft, Key::ArrowRight], CursorIcon::ResizeHorizontal, vec2(3.0, inset), Vec2::X)
    } else {
        ([Key::ArrowUp, Key::ArrowDown], CursorIcon::ResizeVertical, vec2(inset, 3.0), Vec2::Y)
    };
    let pressed = |key| held.has_focus() && ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
    let [more, less] = keys.map(|key| if pressed(key) { 16.0 } else { 0.0 });
    let moved = if held.dragged() { held.drag_delta().dot(along) } else { 0.0 };
    if held.hovered() || held.dragged() || held.has_focus() {
        ui.set_cursor_icon(cursor);
        ui.painter().rect_filled(grip.shrink2(line), 1, theme.accent);
    }
    let back = held.double_clicked();
    let done = back || more != less || held.on_hover_text(name).drag_stopped();
    Pull { by: more - less - moved, back, done }
}
