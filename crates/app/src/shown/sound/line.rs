//! What is drawn of a sound: its button, its line and where it is in it.

use super::{HEAR, PLACE, shared};
use crate::{
    app::Order,
    sheet::{Look, Setter, meta, press, ring},
    shown::{Want, Which},
    texts::PAUSE,
    theme::icon,
    voice::{NOTE, length},
};
use egui::{Id, Key, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use std::time::Duration;

/// A second as a clock writes it.
pub(super) fn clock(second: f64) -> String {
    let all = second as u64;
    if all >= 3600 {
        format!("{}:{:02}:{:02}", all / 3600, all % 3600 / 60, all % 60)
    } else {
        format!("{}:{:02}", all / 60, all % 60)
    }
}

/// Draws the button, the line of its time and where it is in it.
pub fn show(ui: &Ui, set: &Setter, rect: Rect, (of, name): (Which, &str), orders: &mut Vec<Order>) {
    let (theme, words, id) = (set.theme, set.words, Id::unique(("sound", of)));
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
    let end = rect.right() - 6.0 - if time.size().x > 0.0 { time.size().x + 10.0 } else { 0.0 };
    ui.painter().galley(pos2(rect.right() - 6.0 - time.size().x, middle - time.size().y / 2.0), time, theme.muted);
    let line = Rect::from_min_max(pos2(button.right() + 10.0, middle - 2.0), pos2(end, middle + 2.0));
    let part = if now.lasts > 0.0 { (now.second / now.lasts).clamp(0.0, 1.0) as f32 } else { 0.0 };
    ui.painter().rect_filled(line, 2, theme.surface_3);
    let knob = pos2(line.left() + line.width() * part, middle);
    ui.painter().rect_filled(line.with_max_x(knob.x), 2, theme.accent);
    if now.lasts > 0.0 {
        ui.painter().circle_filled(knob, 5.0, theme.accent);
        let said = ui.interact(line.expand2(vec2(4.0, 10.0)), id.with("at"), Sense::click_and_drag());
        said.widget_info(|| WidgetInfo {
            value: Some(now.second),
            ..WidgetInfo::labeled(Role::Slider, true, words.fill(PLACE, name))
        });
        let pointed = said.interact_pointer_pos().filter(|_| said.drag_stopped() || said.clicked());
        let mut goal = pointed.map(|at| f64::from((at.x - line.left()) / line.width()) * now.lasts);
        if said.has_focus() {
            ring(ui, line.expand(6.0), theme);
            let by = ui.input(|input| {
                f64::from(i8::from(input.key_pressed(Key::ArrowRight)) - i8::from(input.key_pressed(Key::ArrowLeft)))
            });
            goal = goal.or((by != 0.0).then_some(now.second + by * 5.0));
        }
        orders.extend(goal.map(|second| Order::File(of, Want::From(second.clamp(0.0, now.lasts)))));
    }
    if now.is_on {
        ui.ctx().request_repaint_after(Duration::from_millis(250));
    }
}
