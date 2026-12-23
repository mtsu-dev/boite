//! What a person presses at the end of a line: a switch, a button, and the one that asks once more.

use super::CONTROL;
use crate::{
    sheet::{Look, Setter, press},
    texts::Text,
    theme::{Face, TEXT_BODY, Theme},
};
use egui::{Color32, Id, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, vec2};

const SURE: Text = Text("Confirm: {}", "Confirmer\u{a0}: {}");

pub fn switch(ui: &Ui, set: &Setter, center: egui::Pos2, name: &str, on: bool) -> bool {
    let theme = set.theme;
    let rect = Rect::from_center_size(center, vec2(48.0, 28.0));
    let pressed = ui.interact(rect, ui.scope_id().with(("switch", name)), Sense::click());
    pressed.widget_info(|| WidgetInfo::selected(Role::Switch, ui.is_enabled(), on, name));
    let way = ui.ctx().animate_bool_with_time(pressed.id, on, 0.15);
    let painter = ui.painter();
    let rim = Stroke::new(2.0, theme.switch_rim.lerp_to_gamma(theme.foreground, way));
    painter.rect(rect, 14, theme.surface_3.lerp_to_gamma(theme.foreground, way), rim, StrokeKind::Inside);
    let knob = rect.left_center() + vec2(14.0 + 20.0 * way, 0.0);
    painter.circle_filled(knob, 10.0, theme.subtle.lerp_to_gamma(theme.background, way));
    if pressed.has_focus() {
        painter.rect_stroke(rect.expand(2.0), 16, Stroke::new(2.0, theme.accent), StrokeKind::Outside);
    }
    if pressed.hovered() {
        ui.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    pressed.clicked()
}

/// What a button that asks once more says now, and whether it was pressed before.
fn asks(ui: &Ui, set: &Setter, (of, does): (&str, &str)) -> (Id, bool, String) {
    let id = ui.scope_id().with(("sure", of, does));
    let asked = ui.data(|data| data.get_temp::<bool>(id)).unwrap_or_default();
    (id, asked, if asked { set.words.fill(SURE, does) } else { does.into() })
}

pub fn sure_wide(ui: &Ui, set: &Setter, what: (&str, &str)) -> f32 {
    button_wide(set, &asks(ui, set, what).2)
}

/// A button for what cannot be taken back: it asks once more before it does it.
pub fn sure_button(ui: &Ui, set: &Setter, place: Rect, what: (&str, &str)) -> bool {
    let (id, asked, does) = asks(ui, set, what);
    let pressed = button(ui, set, place, (what.0, &does), if asked { Look::Outline } else { Look::Bare });
    if pressed {
        ui.data_mut(|data| data.insert_temp(id, !asked));
    }
    pressed && asked
}

fn button_ink(theme: &Theme, look: Look) -> Color32 {
    if look == Look::Primary { theme.accent_ink } else { theme.foreground }
}

pub fn button_wide(set: &Setter, name: &str) -> f32 {
    set.line(name, Theme::text(Face::Medium, TEXT_BODY, Color32::WHITE), f32::INFINITY).size().x + 32.0
}

/// A button in the middle of its place, as wide as it. `of` tells it from the same one of another line.
pub fn button(ui: &Ui, set: &Setter, place: Rect, (of, name): (&str, &str), look: Look) -> bool {
    let place = Rect::from_center_size(place.center(), vec2(place.width(), CONTROL.min(place.height())));
    let pressed = press(ui, ui.scope_id().with(("button", of, name)), place, name, look, set.theme);
    let ink = button_ink(set.theme, look);
    let said = set.line(name, Theme::text(Face::Medium, TEXT_BODY, ink), f32::INFINITY);
    ui.painter().galley(place.center() - said.size() / 2.0, said, ink);
    pressed.clicked()
}
