//! What Shift shows at the end of a row: the few things a person does to many conversations, without opening a menu.

use super::id;
use crate::{
    app::{Order, View},
    menu::{self, COPY_LINK, courses, link},
    order::asleep_until,
    texts::{ARCHIVE, Text},
    theme::icon,
    undo,
};
use api::{
    Time,
    threads::{Snooze, SnoozeParams, Thread},
};
use egui::{Id, Pos2, Ui};

/// What each of them is known by, from the last one.
const NAMES: [&str; 5] = ["archive", "link", "later", "loop", "goal"];

/// Whether the keyboard is on one of them, or the menu of one is open.
pub fn is_used(ui: &Ui, row: Id) -> bool {
    let focused = ui.memory(|memory| memory.focused());
    NAMES.iter().any(|name| focused == Some(row.with(name)))
        || egui::Popup::is_id_open(ui.ctx(), row.with("later").with("popup"))
}

/// Whether they take the place of the two others: while Shift alone is held, on what is not over. What a press begins
/// on stays until it is released: a button that goes away meanwhile is not pressed.
pub fn are_asked(ui: &Ui, thread: &Thread) -> bool {
    let (row, frame) = (id(thread.id), ui.ctx().cumulative_frame_nr());
    let (held, presses) = ui.input(|input| {
        let pointer = &input.pointer;
        (input.modifiers.shift_only(), pointer.any_down() || pointer.any_released())
    });
    let asked = ui.data_mut(|data| {
        let (last, before) = data.get_temp::<(u64, bool)>(row.with("quick")).unwrap_or_default();
        let asked = if presses { before && last + 1 >= frame } else { held };
        data.insert_temp(row.with("quick"), (frame, asked));
        asked
    });
    (asked || is_used(ui, row)) && !thread.archived && !thread.incognito
}

/// Draws them up to that point, and says where they begin.
pub fn show(ui: &Ui, view: &View, thread: &Thread, mut at: Pos2, orders: &mut Vec<Order>) -> f32 {
    let (set, words, row, thread_id) = (view.set, view.set.words, id(thread.id), thread.id);
    let mut button = |name: &str, mark, does: Text| {
        let pressed = menu::small(ui, set, row.with(name), at, mark, words.say(does));
        at.x -= 30.0;
        pressed
    };
    if button("archive", icon::ARCHIVE, ARCHIVE).clicked() {
        orders.push(undo::put_away(view, thread, false));
    }
    if let Some(link) = link(view.store, thread)
        && button("link", icon::LINK, COPY_LINK).clicked()
    {
        orders.push(Order::Copy(link));
    }
    if asleep_until(thread, Time::now()).is_some() {
        if button("later", icon::ALARM, menu::SHOW_NOW).clicked() {
            orders.push(Order::tell::<Snooze>(SnoozeParams { thread_id, until: None }));
        }
    } else {
        let later = button("later", icon::ALARM, menu::SNOOZE);
        menu::put_off_under(set, &later, thread_id, orders);
    }
    for ((mark, does, order), name) in courses(thread).zip(["goal", "loop"]) {
        if button(name, mark, does).clicked() {
            orders.push(order);
        }
    }
    at.x + 14.0
}
