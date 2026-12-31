//! What is drawn of a sound: its button, its line and where it is in it.

use super::{HEAR, PLACE, loud, shared};
use crate::{
    app::Order,
    sheet::{Look, Setter, meta, press, ring, steps},
    shown::{Want, Which},
    texts::PAUSE,
    theme::icon,
    voice::{NOTE, length},
};
use egui::{Color32, Id, Key, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use std::time::Duration;

/// A second as a clock writes it.
pub fn clock(second: f64) -> String {
    let all = second as u64;
    if all >= 3600 {
        format!("{}:{:02}:{:02}", all / 3600, all % 3600 / 60, all % 60)
    } else {
        format!("{}:{:02}", all / 60, all % 60)
    }
}

/// Draws the button, the line of its time and where it is in it.
pub fn show(ui: &Ui, set: &Setter, (id, rect): (Id, Rect), (of, name): (Which, &str), orders: &mut Vec<Order>) {
    let (theme, words) = (set.theme, set.words);
    let mut now = Some(*shared(ui.ctx()).lock()).filter(|now| now.of == Some(of)).unwrap_or_default();
    let note = length(name);
    if let Some(lasts) = note.filter(|_| now.lasts == 0.0) {
        now.lasts = lasts;
    }
    let name = if note.is_some() { words.say(NOTE) } else { name };
    let middle = rect.center().y;
    let button = Rect::from_center_size(pos2(rect.left() + 15.0, middle), vec2(30.0, 30.0));
    let (mark, does) = if now.is_on { (icon::PAUSE, PAUSE) } else { (icon::PLAY, HEAR) };
    let does = words.say(does);
    if press(ui, id.with("does"), button, &format!("{does}: {name}"), Look::Bare, theme).on_hover_text(does).clicked() {
        orders.push(Order::File(of, Want::Play));
    }
    let mark = set.icon(mark, 16.0, theme.foreground);
    ui.painter().galley(button.center() - mark.size() / 2.0, mark, theme.foreground);
    if let Some(trouble) = now.trouble {
        let said = set.text(
            words.say(trouble),
            crate::theme::Theme::text(crate::theme::Face::Text, 13.0, theme.danger),
            rect.width() - 40.0,
        );
        ui.painter().galley(pos2(button.right() + 8.0, middle - said.size().y / 2.0), said, theme.danger);
        return;
    }
    let time = if now.lasts > 0.0 { format!("{} / {}", clock(now.second), clock(now.lasts)) } else { String::new() };
    let time = meta(set, time, theme.muted);
    let volume = (pos2(rect.right() - 2.0, middle), rect.width());
    let right = loud::show(ui, set, id.with("loud"), volume, theme.foreground, orders) - 4.0;
    let end = right - if time.size().x > 0.0 { time.size().x + 10.0 } else { 0.0 };
    ui.painter().galley(pos2(right - time.size().x, middle - time.size().y / 2.0), time, theme.muted);
    let line = Rect::from_min_max(pos2(button.right() + 10.0, middle - 2.0), pos2(end, middle + 2.0));
    let (goal, _) =
        slide(ui, set, (id.with("at"), line), (now.second, now.lasts), (name, false), (theme.surface_3, theme.accent));
    orders.extend(goal.map(|second| Order::File(of, Want::From(second))));
    if now.is_on {
        ui.ctx().request_repaint_after(Duration::from_millis(250));
    }
}

/// The line of what goes on, and where it is in it. Returns the second that the person goes to, and whether they hold
/// it: it says each place on their way when that `shows` something.
pub fn slide(
    ui: &Ui,
    set: &Setter,
    (id, line): (Id, Rect),
    (second, lasts): (f64, f64),
    (name, shows): (&str, bool),
    (ground, ink): (Color32, Color32),
) -> (Option<f64>, bool) {
    let part = if lasts > 0.0 { (second / lasts).clamp(0.0, 1.0) as f32 } else { 0.0 };
    ui.painter().rect_filled(line, 2, ground);
    let knob = pos2(line.left() + line.width() * part, line.center().y);
    ui.painter().rect_filled(line.with_max_x(knob.x), 2, ink);
    if lasts <= 0.0 {
        return (None, false);
    }
    ui.painter().circle_filled(knob, 5.0, ink);
    let said = ui.interact(line.expand2(vec2(4.0, 10.0)), id, Sense::click_and_drag());
    said.widget_info(|| WidgetInfo {
        value: Some(second),
        ..WidgetInfo::labeled(Role::Slider, true, set.words.fill(PLACE, name))
    });
    let goes = said.drag_stopped() || said.clicked() || shows && said.dragged();
    let pointed = said.interact_pointer_pos().filter(|_| goes);
    let mut goal = pointed.map(|at| f64::from((at.x - line.left()) / line.width()) * lasts);
    // How far along it is changes as it plays, which nobody is told each second.
    ui.ctx().accesskit_node_builder(id, |node| node.set_description(clock(second)));
    let asked = steps(ui, &said, None);
    if asked != 0 {
        goal = Some(second + asked as f64 * 5.0);
    }
    if said.has_focus() {
        ring(ui, line.expand(6.0), set.theme);
        let by = ui.input(|input| {
            f64::from(i8::from(input.key_pressed(Key::ArrowRight)) - i8::from(input.key_pressed(Key::ArrowLeft)))
        });
        goal = goal.or((by != 0.0).then_some(second + by * 5.0));
    }
    (goal.map(|second| second.clamp(0.0, lasts)), said.dragged())
}
