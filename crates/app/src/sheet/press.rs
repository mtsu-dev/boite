//! What a person presses, and the ring that says where the keyboard is.

use super::{Look, Setter};
use crate::{
    menu, motion, phone,
    theme::{self, RADIUS_LG, RADIUS_MD, Theme},
};
use egui::{
    Color32, CornerRadius, CursorIcon, Galley, Id, Pos2, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui,
    UiBuilder, Vec2, WidgetInfo, accesskit::Action,
};
use std::{ops::RangeInclusive, sync::Arc};

/// How many steps a reader of the screen takes a slider up by, or down. One that is pressed has no place for it. It says how
/// far along it is where it is told from where to where that goes. Comes after its `widget_info`, which has it pressed.
pub fn steps(ui: &Ui, slider: &Response, goes: Option<RangeInclusive<f64>>) -> isize {
    ui.ctx().accesskit_node_builder(slider.id, |node| {
        if let Some(goes) = goes {
            node.set_min_numeric_value(*goes.start());
            node.set_max_numeric_value(*goes.end());
        }
        node.add_action(Action::Increment);
        node.add_action(Action::Decrement);
        node.remove_action(Action::Click);
    });
    let asked = |action| ui.input(|input| input.num_accesskit_action_requests(slider.id, action)) as isize;
    asked(Action::Increment) - asked(Action::Decrement)
}

/// A place of the same layer that is hidden or cut apart from the rest.
pub fn part(ui: &Ui, id: Id, shown: Rect) -> Ui {
    // Who reads the screen finds it where it stands, and what scrolls it around it.
    let builder = UiBuilder::new().layer_id(ui.layer_id()).max_rect(shown).accessibility_parent(ui.unique_id());
    let mut part = Ui::new(ui.ctx().clone(), id, builder);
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
    if phone::is_on(ui.ctx()) && (response.clicked() || response.secondary_clicked()) {
        menu::presses(ui.ctx(), id, name);
    }
    let corners = CornerRadius::same(RADIUS_MD);
    let is_held = response.is_pointer_button_down_on();
    let lit = match look {
        Look::Link | Look::Drawn => 0.0,
        Look::Pill => motion::light(ui.ctx(), id, response.hovered() || is_held),
        Look::Bare | Look::Outline | Look::Primary => motion::light(ui.ctx(), id, response.hovered()),
    };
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
        Look::Pill => {
            let ground = theme.card.lerp_to_gamma(theme.surface_2, lit);
            let edge = theme.border.lerp_to_gamma(theme.edge, lit);
            let line = Theme::hairline(ground.blend(edge));
            ui.painter().rect(rect, CornerRadius::same(RADIUS_LG), ground, line, StrokeKind::Inside);
        }
        Look::Primary => drop(ui.painter().rect_filled(rect, corners, theme.accent)),
    }
    if response.hovered() {
        ui.set_cursor_icon(CursorIcon::PointingHand);
    }
    if lit > 0.0 && look != Look::Pill {
        let over = if is_held && response.hovered() { theme.active } else { theme.hover.gamma_multiply(lit) };
        ui.painter().rect_filled(rect, corners, over);
    }
    if response.has_focus() {
        // The ring is of the same colour as a primary button: a gap tells them apart.
        ring(ui, if look == Look::Primary { rect.expand(2.0) } else { rect }, theme);
    }
    response
}

/// The ink of what stands on it, which lights up with its ground.
pub fn ink(ui: &Ui, pressed: &Response, theme: &Theme) -> Color32 {
    theme.muted.lerp_to_gamma(theme.foreground, motion::lit(ui.ctx(), pressed.id))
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
    told_button(ui, set, center, (icon, size), (name, name), on)
}

/// The same, with more in its tooltip than its name.
pub fn told_button(
    ui: &Ui,
    set: &Setter,
    center: Pos2,
    (icon, size): (char, f32),
    (name, told): (&str, &str),
    on: bool,
) -> bool {
    let ink = if on { set.theme.muted } else { set.theme.faint };
    let galley = set.icon(icon, size, ink);
    let rect = Rect::from_center_size(center, Vec2::splat(theme::CONTROL_HEAD));
    let pressed =
        on && press(ui, ui.scope_id().with(name), rect, name, Look::Bare, set.theme).on_hover_text(told).clicked();
    ui.painter().galley(center - galley.size() / 2.0, galley, ink);
    pressed
}

/// The same for a sign that turns while what it does is being done. It says so too to who asked for no motion.
pub fn turning(ui: &Ui, set: &Setter, center: Pos2, (icon, size): (char, f32), name: &str, turns: bool) -> bool {
    if !turns {
        return icon_button(ui, set, center, icon, size, name, true);
    }
    let rect = Rect::from_center_size(center, Vec2::splat(theme::CONTROL_HEAD));
    let pressed = press(ui, ui.scope_id().with(name), rect, name, Look::Bare, set.theme).on_hover_text(name);
    turn(ui, &pressed, set.icon(icon, size, set.theme.muted), set.theme.muted);
    pressed.clicked()
}

/// Draws the sign of a button that turns.
pub fn turn(ui: &Ui, pressed: &Response, sign: Arc<Galley>, ink: Color32) {
    ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_busy());
    let mut sign = egui::epaint::TextShape::new(pressed.rect.center() - sign.size() / 2.0, sign, ink);
    if !motion::is_still(ui.ctx()) {
        let turn = (ui.input(|input| input.time) / 0.9).fract() as f32 * std::f32::consts::TAU;
        sign = sign.with_angle_and_anchor(turn, egui::Align2::CENTER_CENTER);
        ui.ctx().request_repaint_after_secs(1.0 / 60.0);
    }
    ui.painter().add(sign);
}

/// The room a text takes: all of the width once it wraps, as in a browser.
pub fn extent(galley: &Galley, width: f32) -> Vec2 {
    let wraps = galley.rows.split_last().is_some_and(|(_, rows)| rows.iter().any(|row| !row.ends_with_newline));
    Vec2::new(if wraps { width } else { galley.size().x }, galley.size().y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{
        Context, Event, RawInput,
        accesskit::{ActionRequest, TreeId},
        pos2,
    };

    #[test]
    fn a_reader_takes_a_slider_a_step_up_or_down() {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let id = Id::unique("slider");
        let frame = |asked: &[Action]| {
            let asked = asked.iter().map(|action| ActionRequest {
                action: *action,
                target_tree: TreeId::ROOT,
                target_node: id.accesskit_id(),
                data: None,
            });
            let events = asked.map(Event::AccessKitActionRequest).collect();
            let mut by = 0;
            let mut output = ctx.run_ui(RawInput { events, ..RawInput::default() }, |ui| {
                let place = Rect::from_min_size(pos2(0.0, 0.0), Vec2::splat(40.0));
                let slider = ui.interact(place, id, Sense::click_and_drag());
                slider.widget_info(|| WidgetInfo::slider(true, 1.0, "Level"));
                by = steps(ui, &slider, Some(0.0..=4.0));
            });
            let update = output.platform_output.accesskit_update.take().expect("nothing is said");
            output.drop_without_applying_deltas();
            let (_, node) = update.nodes.into_iter().find(|(one, _)| *one == id.accesskit_id()).unwrap();
            assert_eq!((node.min_numeric_value(), node.max_numeric_value()), (Some(0.0), Some(4.0)));
            (by, [Action::Increment, Action::Decrement, Action::Click].map(|action| node.supports_action(action)))
        };
        assert_eq!(frame(&[]), (0, [true, true, false]), "a press has no place in it");
        assert_eq!(frame(&[Action::Increment, Action::Increment]).0, 2);
        assert_eq!(frame(&[Action::Decrement]).0, -1);
    }
}
