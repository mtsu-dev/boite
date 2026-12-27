//! What a person presses, and the ring that says where the keyboard is.

use super::{Look, Setter};
use crate::theme::{self, RADIUS_MD, Theme};
use egui::{
    CornerRadius, CursorIcon, Galley, Id, Pos2, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2,
    WidgetInfo,
};

/// A place of the same layer that is hidden or cut apart from the rest.
pub fn part(ui: &Ui, id: Id, shown: Rect) -> Ui {
    let mut part = Ui::new(ui.ctx().clone(), id, UiBuilder::new().layer_id(ui.layer_id()).max_rect(shown));
    part.set_clip_rect(ui.clip_rect().intersect(shown));
    part
}

/// The ground of something that is pressed, with its name for who cannot see it.
pub fn press(ui: &Ui, id: Id, rect: Rect, name: &str, look: Look, theme: &Theme) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| {
        let kind = if look == Look::Link { Role::Link } else { Role::Button };
        WidgetInfo::labeled(kind, ui.is_enabled(), name)
    });
    let corners = CornerRadius::same(RADIUS_MD);
    match look {
        Look::Link | Look::Bare | Look::Drawn => {}
        Look::Outline => {
            ui.painter().rect(
                rect,
                corners,
                theme.surface_2,
                Theme::hairline(theme.surface_2.blend(theme.edge)),
                StrokeKind::Inside,
            );
        }
        Look::Primary => drop(ui.painter().rect_filled(rect, corners, theme.accent)),
    }
    if response.hovered() {
        ui.set_cursor_icon(CursorIcon::PointingHand);
        if !matches!(look, Look::Link | Look::Drawn) {
            let over = if response.is_pointer_button_down_on() { theme.active } else { theme.hover };
            ui.painter().rect_filled(rect, corners, over);
        }
    }
    if response.has_focus() {
        // The ring is of the same colour as a primary button: a gap tells them apart.
        ring(ui, if look == Look::Primary { rect.expand(2.0) } else { rect }, theme);
    }
    response
}

/// Whether it is pressed for what it does, which its icon tells: what a press began on may have become its contrary
/// before it was released.
pub fn taken(ui: &Ui, pressed: &Response, icon: char) -> bool {
    let id = pressed.id.with("began");
    let held = pressed.is_pointer_button_down_on();
    let began = ui.data_mut(|data| if held { Some(*data.get_temp_mut_or(id, icon)) } else { data.remove_temp(id) });
    pressed.clicked() && began.is_none_or(|began| began == icon)
}

/// Says where the keyboard is. What is cut at the edge of its list has the whole ring too.
pub fn ring(ui: &Ui, rect: Rect, theme: &Theme) {
    let rect = rect.intersect(ui.clip_rect().shrink(2.0));
    ui.painter().rect_stroke(rect, RADIUS_MD, Stroke::new(2.0, theme.accent), StrokeKind::Outside);
}

/// A button that is only an icon.
pub fn icon_button(ui: &Ui, set: &Setter, center: Pos2, icon: char, size: f32, name: &str, on: bool) -> bool {
    let ink = if on { set.theme.muted } else { set.theme.faint };
    let galley = set.icon(icon, size, ink);
    let rect = Rect::from_center_size(center, Vec2::splat(theme::CONTROL_HEAD));
    let pressed =
        on && press(ui, ui.scope_id().with(name), rect, name, Look::Bare, set.theme).on_hover_text(name).clicked();
    ui.painter().galley(center - galley.size() / 2.0, galley, ink);
    pressed
}

/// The room a text takes: all of the width once it wraps, as in a browser.
pub fn extent(galley: &Galley, width: f32) -> Vec2 {
    let wraps = galley.rows.split_last().is_some_and(|(_, rows)| rows.iter().any(|row| !row.ends_with_newline));
    Vec2::new(if wraps { width } else { galley.size().x }, galley.size().y)
}
