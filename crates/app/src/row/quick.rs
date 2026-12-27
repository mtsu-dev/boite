//! What Shift shows at the end of a row: the few things a person does to many conversations, without opening a menu.

use crate::{
    app::{Order, View},
    menu::{self, COPY_LINK, courses, link},
    order::asleep_until,
    sheet::taken,
    texts::{ARCHIVE, Text, UNTIL_RESTORED},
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
pub fn are_asked(ui: &Ui, thread: &Thread, row: Id) -> bool {
    let frame = ui.ctx().cumulative_frame_nr();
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
pub fn show(ui: &Ui, view: &View, (thread, row): (&Thread, Id), mut at: Pos2, orders: &mut Vec<Order>) -> f32 {
    let (set, words, thread_id) = (view.set, view.set.words, thread.id);
    let mut button = |name: &str, mark, does: Text| {
        let pressed = menu::faint(ui, set, row.with(name), at, (mark, 15.0), words.say(does));
        let tells = if name == NAMES[0] { UNTIL_RESTORED } else { does };
        let pressed = pressed.on_hover_text(words.say(tells));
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
        if taken(ui, &button(name, mark, does), mark) {
            orders.push(order);
        }
    }
    at.x + 14.0
}
