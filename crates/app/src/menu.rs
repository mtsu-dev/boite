//! The lines of a menu, and the menu of a conversation, the same in the list and in the title bar.

use crate::{
    app::{Order, Shown, View},
    naming::Named,
    panel::{Surface, Wish},
    sheet::{Look, Setter, press},
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{
    Time,
    branches::{ForkParams, PointParams},
    pulls::Badge,
    threads::{ArchiveParams, PinParams, SnoozeParams, Thread},
};
use chrono::{DateTime, Datelike, Days, Local, NaiveTime, Weekday};
use egui::{
    Id, Key, Modifiers, Popup, Rect, Response, Sense, SetOpenCommand, Ui, containers::menu::SubMenu, pos2, vec2,
};

const LINE: f32 = 34.0;

/// Opens under what was pressed.
pub fn under(pressed: &Response, inside: impl FnOnce(&mut Ui)) {
    Popup::menu(pressed).gap(6.0).show(inside);
}

/// Opens where the second button was pressed, or from the keyboard as the menus of a system do.
pub fn beside(ui: &Ui, row: &Response, inside: impl FnOnce(&mut Ui)) {
    let asked = row.has_focus() && ui.input_mut(|input| input.consume_key(Modifiers::SHIFT, Key::F10));
    let menu = Popup::context_menu(row);
    let menu =
        if asked { menu.open_memory(SetOpenCommand::Bool(true)).at_position(row.rect.left_bottom()) } else { menu };
    menu.show(inside);
}

fn line(ui: &mut Ui, set: &Setter, mark: Option<char>, name: &str, end: Option<char>) -> Response {
    let theme = set.theme;
    let text = set.line(name, Theme::text(Face::Text, TEXT_BODY, theme.foreground), 320.0);
    let width = 54.0 + text.size().x + if end.is_some() { 26.0 } else { 0.0 };
    let place = ui.allocate_response(vec2(width.max(212.0), LINE), Sense::hover()).rect;
    let pressed = press(ui, ui.scope_id().with(name), place, name, Look::Bare, theme);
    let middle = place.center().y;
    for (mark, x) in [(mark, place.left() + 18.0), (end, place.right() - 17.0)] {
        if let Some(mark) = mark {
            let mark = set.icon(mark, 16.0, theme.muted);
            ui.painter().galley(pos2(x, middle) - mark.size() / 2.0, mark, theme.muted);
        }
    }
    ui.painter().galley(pos2(place.left() + 37.0, middle - text.size().y / 2.0), text, theme.foreground);
    pressed
}

/// One line. Says whether it was chosen, which closes the menu.
pub fn item(ui: &mut Ui, set: &Setter, mark: char, name: &str) -> bool {
    let chosen = line(ui, set, Some(mark), name, None).clicked();
    if chosen {
        ui.close();
    }
    chosen
}

/// One line that opens others beside it.
pub fn more(ui: &mut Ui, set: &Setter, mark: char, name: &str) -> Response {
    line(ui, set, Some(mark), name, Some(icon::CHEVRON_RIGHT))
}

/// One line, with the key that does the same.
pub fn keyed(ui: &mut Ui, set: &Setter, mark: char, name: &str, key: &str) -> bool {
    let line = line(ui, set, Some(mark), name, None);
    let key = set.line(key, Theme::text(Face::Mono, TEXT_META, set.theme.subtle), f32::INFINITY);
    ui.painter().galley(line.rect.right_center() - vec2(16.0, 0.0) - key.size() / 2.0, key, set.theme.subtle);
    if line.clicked() {
        ui.close();
    }
    line.clicked()
}

/// One line of a list that is counted.
pub fn numbered(ui: &mut Ui, set: &Setter, number: usize, name: &str) -> bool {
    let line = line(ui, set, None, name, None);
    let number = crate::sheet::meta(set, number.to_string(), set.theme.subtle);
    ui.painter().galley(line.rect.left_center() + vec2(18.0, 0.0) - number.size() / 2.0, number, set.theme.subtle);
    if line.clicked() {
        ui.close();
    }
    line.clicked()
}

/// A line that is on or off.
pub fn choice(ui: &mut Ui, set: &Setter, on: bool, name: &str) -> bool {
    let line = line(ui, set, on.then_some(icon::CHECK), name, None);
    line.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, name));
    line.clicked()
}

pub fn rule(ui: &mut Ui, set: &Setter) {
    let place = ui.allocate_response(vec2(20.0, 11.0), Sense::hover()).rect;
    ui.painter().hline(place.shrink2(vec2(9.0, 0.0)).x_range(), place.center().y, Theme::hairline(set.theme.border));
}

/// What can be done with a conversation. Its last message is known when it is open: a copy goes on from there.
pub fn conversation(ui: &mut Ui, view: &View, thread: &Thread, named: Named, orders: &mut Vec<Order>) {
    let (set, words, thread_id) = (view.set, view.set.words, thread.id);
    if item(ui, set, icon::PENCIL, words.rename) {
        orders.push(Order::Name(named, thread.title.clone()));
    }
    if item(ui, set, icon::SPARKLES, words.retitle) {
        orders.push(Order::Retitle(thread_id));
    }
    if thread.archived {
        if item(ui, set, icon::ARCHIVE, words.restore) {
            orders.push(Order::Archive(ArchiveParams { thread_id, archived: Some(false), only_if_idle: false }));
        }
    } else {
        put_away(ui, set, thread, orders);
    }
    let last = view.store.open.as_ref().filter(|open| open.thread == thread_id).and_then(|open| open.messages.last());
    if let Some(last) = last
        && item(ui, set, icon::FORK, words.fork_whole)
    {
        let point = PointParams { thread_id, message_id: last.head.id };
        orders.push(Order::Fork(ForkParams { point, worktree: false }));
    }
    let has_crew = view.store.threads.iter().any(|other| other.parent_thread_id == Some(thread_id));
    if has_crew && item(ui, set, icon::BOT, words.crew_of()) {
        orders.push(Order::Show(Shown::Thread(thread_id)));
        orders.push(Order::Panel(Wish::Show(Surface::Agents)));
    }
    rule(ui, set);
    place(ui, set, thread, view.store.pull(thread_id), orders);
    rule(ui, set);
    // What cannot be taken back is asked for twice.
    let delete = line(ui, set, Some(icon::TRASH), words.delete, Some(icon::CHEVRON_RIGHT));
    SubMenu::new().show(ui, &delete, |ui| {
        if item(ui, set, icon::TRASH, &words.delete_named(&thread.title)) {
            orders.push(Order::Delete(thread_id));
        }
    });
}

/// The ways to have it out of the list, from the lightest.
fn put_away(ui: &mut Ui, set: &Setter, thread: &Thread, orders: &mut Vec<Order>) {
    let (words, thread_id) = (set.words, thread.id);
    if item(ui, set, icon::PIN, if thread.pinned { words.unpin } else { words.pin }) {
        orders.push(Order::Pin(PinParams { thread_id, pinned: Some(!thread.pinned) }));
    }
    let later = line(ui, set, Some(icon::MOON), words.snooze, Some(icon::CHEVRON_RIGHT));
    SubMenu::new().show(ui, &later, |ui| {
        for (name, until) in later_than(set, Local::now()) {
            if item(ui, set, icon::CLOCK, name) {
                orders.push(Order::Snooze(SnoozeParams { thread_id, until: Some(until) }));
            }
        }
    });
    for (mark, name, only_if_idle) in [(icon::CHECK, words.mark_done, true), (icon::ARCHIVE, words.archive, false)] {
        if item(ui, set, mark, name) {
            orders.push(Order::Archive(ArchiveParams { thread_id, archived: None, only_if_idle }));
        }
    }
}

/// Where it works: its folder, its branch and its pull request, by their names.
fn place(ui: &mut Ui, set: &Setter, thread: &Thread, pull: Option<&Badge>, orders: &mut Vec<Order>) {
    if item(ui, set, icon::HASH, set.words.copy_id) {
        orders.push(Order::Copy(thread.id.to_string()));
    }
    if item(ui, set, icon::FOLDER, set.words.copy_path) {
        orders.push(Order::Copy(thread.cwd.clone()));
    }
    if let Some(branch) = &thread.branch
        && item(ui, set, icon::BRANCH, &format!("{} {branch}", set.words.copy_branch))
    {
        orders.push(Order::Copy(branch.clone()));
    }
    if let Some(pull) = pull
        && item(ui, set, icon::PULL_OPEN, &format!("Pull request #{}", pull.number))
    {
        orders.push(Order::Visit(pull.url.clone()));
    }
}

/// The moments a conversation can be put off to. This evening is no choice once it is less than an hour away.
fn later_than(set: &Setter, now: DateTime<Local>) -> Vec<(&'static str, Time)> {
    let words = set.words;
    let at = |days: u64, hour: u32| {
        let day = now.date_naive().checked_add_days(Days::new(days))?;
        let moment = day.and_time(NaiveTime::from_hms_opt(hour, 0, 0)?).and_local_timezone(Local).earliest()?;
        Some(Time(moment.timestamp_millis()))
    };
    let hour = Time(now.timestamp_millis() + 3_600_000);
    let monday = 7 - u64::from(now.weekday().days_since(Weekday::Mon));
    [
        (words.in_an_hour, Some(hour)),
        (words.this_evening, at(0, 18).filter(|evening| evening.0 > hour.0)),
        (words.tomorrow, at(1, 9)),
        (words.next_week, at(monday, 9)),
    ]
    .into_iter()
    .filter_map(|(name, at)| Some((name, at?)))
    .collect()
}

/// The place of a small button that opens a menu, or does something, at the end of a line.
pub fn small(ui: &Ui, set: &Setter, id: Id, center: egui::Pos2, mark: char, name: &str) -> Response {
    let place = Rect::from_center_size(center, vec2(30.0, 30.0));
    let pressed = press(ui, id, place, name, Look::Bare, set.theme).on_hover_text(name);
    let ink = if pressed.hovered() { set.theme.foreground } else { set.theme.suggestion };
    let mark = set.icon(mark, 15.0, ink);
    ui.painter().galley(center - mark.size() / 2.0, mark, ink);
    pressed
}
