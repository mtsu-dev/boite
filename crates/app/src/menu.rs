//! The lines of a menu, and the menu of a conversation, the same in the list and in the title bar.

use crate::{
    app::{Order, Shown, View},
    export,
    naming::Named,
    panel::{Surface, Wish},
    search::{HERE, Sought},
    sheet::{Look, Setter, press},
    texts::{ARCHIVE, COPY_PATH, CREW_OF, FORK_HERE, MARK_DONE, RENAME, RESTORE, Text},
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon},
    words::Words,
};
use api::{
    Time,
    branches::{Fork, ForkParams, PointParams},
    moves::{self, MoveParams},
    projects::Project,
    pulls::Badge,
    threads::{Archive, ArchiveParams, Pin, PinParams, Remove, Retitle, Snooze, SnoozeParams, Thread, ThreadParams},
};
use chrono::{DateTime, Datelike, Days, Local, NaiveTime, Weekday};
use egui::{
    Color32, Id, Key, Modifiers, Popup, Rect, Response, ScrollArea, Sense, SetOpenCommand, Ui,
    containers::menu::SubMenu, pos2, vec2,
};

const DELETE_NAMED: Text = Text("Delete \"{}\"", "Supprimer « {} »");
const PIN: Text = Text("Pin", "Épingler");
const UNPIN: Text = Text("Unpin", "Désépingler");
const SNOOZE: Text = Text("Hide until later", "Masquer jusqu'à plus tard");
const IN_AN_HOUR: Text = Text("In an hour", "Dans une heure");
const THIS_EVENING: Text = Text("This evening", "Ce soir");
const TOMORROW: Text = Text("Tomorrow morning", "Demain matin");
const NEXT_WEEK: Text = Text("Next week", "La semaine prochaine");
const COPY_BRANCH: Text = Text("Copy branch", "Copier la branche");
const RETITLE: Text = Text("Regenerate title", "Régénérer le titre");
const COPY_ID: Text = Text("Copy conversation ID", "Copier l'identifiant de la conversation");
const DELETE: Text = Text("Delete", "Supprimer");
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
    lines(ui, set, (mark, end, set.theme.foreground), name, None)
}

/// A line, with what comes of it under its name.
fn lines(
    ui: &mut Ui,
    set: &Setter,
    (mark, end, ink): (Option<char>, Option<char>, Color32),
    name: &str,
    about: Option<&str>,
) -> Response {
    let theme = set.theme;
    let text = set.line(name, Theme::text(Face::Text, TEXT_BODY, ink), 320.0);
    let about = about.map(|about| set.line(about, Theme::text(Face::Text, TEXT_META, theme.subtle), 320.0));
    let under = about.as_ref().map_or(0.0, |about| about.size().y);
    let wide = text.size().x.max(about.as_ref().map_or(0.0, |about| about.size().x));
    let width = 54.0 + wide + if end.is_some() { 26.0 } else { 0.0 };
    let place = ui.allocate_response(vec2(width.max(212.0), LINE + under), Sense::hover()).rect;
    let pressed = press(ui, ui.scope_id().with(name), place, name, Look::Bare, theme);
    let middle = place.top() + LINE / 2.0;
    let quiet = if ink == theme.foreground { theme.muted } else { ink };
    for (mark, x) in [(mark, place.left() + 18.0), (end, place.right() - 17.0)] {
        if let Some(mark) = mark {
            let mark = set.icon(mark, 16.0, quiet);
            ui.painter().galley(pos2(x, middle) - mark.size() / 2.0, mark, quiet);
        }
    }
    ui.painter().galley(pos2(place.left() + 37.0, middle - text.size().y / 2.0), text, ink);
    if let Some(about) = about {
        ui.painter().galley(pos2(place.left() + 37.0, place.bottom() - 7.0 - under), about, theme.subtle);
    }
    pressed
}

/// The name of the lines that follow.
pub fn head(ui: &mut Ui, set: &Setter, name: &str) {
    let name = set.line(name, Theme::text(Face::Title, TEXT_META, set.theme.foreground), f32::INFINITY);
    let place = ui.allocate_response(vec2(name.size().x + 24.0, 30.0), Sense::hover()).rect;
    ui.painter().galley(place.left_center() + vec2(12.0, -name.size().y / 2.0), name, set.theme.foreground);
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

/// One line that takes something away, and opens the one that does it.
pub fn grave(ui: &mut Ui, set: &Setter, name: &str, about: Option<&str>) -> Response {
    lines(ui, set, (Some(icon::TRASH), Some(icon::CHEVRON_RIGHT), set.theme.danger), name, about)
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

/// A line that is on or off, with what it does under its name.
pub fn choice(ui: &mut Ui, set: &Setter, on: bool, name: &str, about: Option<&str>) -> bool {
    let line = lines(ui, set, (on.then_some(icon::CHECK), None, set.theme.foreground), name, about);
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
    if item(ui, set, icon::PENCIL, words.say(RENAME)) {
        orders.push(Order::Name(named, thread.title.clone()));
    }
    if item(ui, set, icon::SPARKLES, words.say(RETITLE)) {
        orders.push(Order::tell::<Retitle>(ThreadParams { thread_id }));
    }
    if thread.archived {
        if item(ui, set, icon::ARCHIVE, words.say(RESTORE)) {
            orders.push(Order::tell::<Archive>(ArchiveParams {
                thread_id,
                archived: Some(false),
                only_if_idle: false,
            }));
        }
    } else {
        put_away(ui, view, thread, orders);
    }
    let last = view.store.open.as_ref().filter(|open| open.thread == thread_id).and_then(|open| open.messages.last());
    if let Some(last) = last
        && item(ui, set, icon::FORK, words.say(FORK_HERE))
    {
        let point = PointParams { thread_id, message_id: last.head.id };
        orders.push(Order::fork::<Fork>(ForkParams { point, worktree: false }));
    }
    if last.is_some() && item(ui, set, icon::SEARCH, words.say(HERE)) {
        orders.push(Order::Seek(Sought::Here));
    }
    let has_crew = view.store.threads.iter().any(|other| other.parent_thread_id == Some(thread_id));
    if has_crew && item(ui, set, icon::BOT, words.say(CREW_OF)) {
        orders.push(Order::Show(Shown::Thread(thread_id)));
        orders.push(Order::Panel(Wish::Show(Surface::Agents)));
    }
    export::choose(ui, set, thread_id, orders);
    rule(ui, set);
    place(ui, set, thread, view.store.pull(thread_id), orders);
    move_to(ui, view, thread, orders);
    rule(ui, set);
    // It goes for good once its time is over, and is asked for twice.
    let days = days(view, "threadDeletionRetentionDays", 30);
    let purged = words.after(days, PURGED, PURGED_DAY).unwrap_or_default();
    let delete = grave(ui, set, words.say(DELETE), (days > 0).then_some(&*purged));
    SubMenu::new().show(ui, &delete, |ui| {
        if item(ui, set, icon::TRASH, &words.fill(DELETE_NAMED, &thread.title)) {
            orders.push(Order::tell::<Remove>(ThreadParams { thread_id }));
        }
    });
}

/// The ways to have it out of the list, from the lightest.
fn put_away(ui: &mut Ui, view: &View, thread: &Thread, orders: &mut Vec<Order>) {
    let (set, words, thread_id) = (view.set, view.set.words, thread.id);
    if item(ui, set, icon::PIN, if thread.pinned { words.say(UNPIN) } else { words.say(PIN) }) {
        orders.push(Order::tell::<Pin>(PinParams { thread_id, pinned: Some(!thread.pinned) }));
    }
    let later = line(ui, set, Some(icon::ALARM), words.say(SNOOZE), Some(icon::CHEVRON_RIGHT));
    SubMenu::new().show(ui, &later, |ui| {
        for (name, until) in later_than(set, Local::now()) {
            if item(ui, set, icon::CLOCK, name) {
                orders.push(Order::tell::<Snooze>(SnoozeParams { thread_id, until: Some(until) }));
            }
        }
    });
    let days = days(view, "threadDoneRetentionDays", 3);
    let kept = words.after(days, DONE, DONE_DAY).unwrap_or_else(|| words.say(DONE_FOR_GOOD).into());
    for (mark, name, about, only_if_idle) in [
        (icon::CIRCLE_CHECK, words.say(MARK_DONE), &*kept, true),
        (icon::ARCHIVE, words.say(ARCHIVE), words.say(ARCHIVED), false),
    ] {
        if lines(ui, set, (Some(mark), None, set.theme.foreground), name, Some(about)).clicked() {
            ui.close();
            orders.push(Order::tell::<Archive>(ArchiveParams { thread_id, archived: None, only_if_idle }));
        }
    }
}

const DONE: Text = Text("Done · Deleted after {} days", "Terminés · Suppression après {} jours");
const DONE_DAY: Text = Text("Done · Deleted after 1 day", "Terminés · Suppression après 1 jour");
const DONE_FOR_GOOD: Text = Text("Done · Never deleted by itself", "Terminés · Sans suppression automatique");
const ARCHIVED: Text = Text("Archived until restored", "Archivés jusqu’à restauration");
const PURGED: Text = Text("Purged after {} days", "Purge après {} jours");
const PURGED_DAY: Text = Text("Purged after 1 day", "Purge après 1 jour");
const MOVE: Text = Text("Move to a project", "Déplacer vers un projet");

/// How many days the core keeps something.
fn days(view: &View, key: &str, usual: u64) -> u64 {
    view.store.settings.get(key).and_then(serde_json::Value::as_u64).unwrap_or(usual)
}

impl Words {
    /// What comes after that many days, or nothing when it never does.
    fn after(&self, days: u64, many: Text, one: Text) -> Option<String> {
        (days > 0).then(|| if days == 1 { self.say(one).into() } else { self.fill(many, days) })
    }
}

/// The other projects it can go to. A subagent stays with its parent, and a mochi has no project.
fn move_to(ui: &mut Ui, view: &View, thread: &Thread, orders: &mut Vec<Order>) {
    let own = |project: &&Project| Some(project.id) != thread.project_id;
    let projects: Vec<_> = view.store.projects.iter().filter(own).collect();
    if projects.is_empty() || thread.project_id.is_none() || thread.parent_thread_id.is_some() {
        return;
    }
    let to = more(ui, view.set, icon::MOVE, view.set.words.say(MOVE));
    SubMenu::new().show(ui, &to, |ui| {
        ScrollArea::vertical().max_height(LINE * 9.0).show(ui, |ui| {
            for project in projects {
                if item(ui, view.set, icon::FOLDER, &project.name) {
                    let params = MoveParams { thread_id: thread.id, project_id: project.id, stop_background: None };
                    orders.push(Order::tell::<moves::Move>(params));
                }
            }
        });
    });
}

/// Where it works: its folder, its branch and its pull request, by their names.
fn place(ui: &mut Ui, set: &Setter, thread: &Thread, pull: Option<&Badge>, orders: &mut Vec<Order>) {
    if item(ui, set, icon::COPY, set.words.say(COPY_ID)) {
        orders.push(Order::Copy(thread.id.to_string()));
    }
    if item(ui, set, icon::FOLDER, set.words.say(COPY_PATH)) {
        orders.push(Order::Copy(thread.cwd.clone()));
    }
    if let Some(branch) = &thread.branch
        && item(ui, set, icon::BRANCH, &format!("{} {branch}", set.words.say(COPY_BRANCH)))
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
        (words.say(IN_AN_HOUR), Some(hour)),
        (words.say(THIS_EVENING), at(0, 18).filter(|evening| evening.0 > hour.0)),
        (words.say(TOMORROW), at(1, 9)),
        (words.say(NEXT_WEEK), at(monday, 9)),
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
