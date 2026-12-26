//! The bar of the window: where one was, what the list shows, what can be begun, and the conversation in view.

mod chips;

use crate::{
    app::{Order, Shown, View},
    asks, cut,
    desk::bar,
    habits::Control,
    incidents::INCIDENTS,
    menu, mochis,
    naming::Named,
    order::{Awaited, Row, State},
    panel::Wish,
    search::Sought,
    sheet::{Look, icon_button, meta, press},
    sidebar::Sidebar,
    store::Request,
    texts::{ADD_PROJECT, BACK, DISPLAY, FORWARD, NEW_CONVERSATION, Text},
    theme::{FRAME_GAP, Face, TITLEBAR, Theme, icon},
    times::elapsed,
};
use api::{Time, threads::Thread};
use egui::{FontId, Id, Rect, Ui, pos2, vec2};

const SIDEBAR: Text = Text("Toggle the sidebar", "Afficher ou masquer la barre latérale");
const SEARCH: Text = Text("Search", "Rechercher");
const PARENT: Text = Text("Parent conversation", "Conversation principale");
const TO_LIST: Text = Text("Back to the {} conversations", "Revenir aux conversations de {}");
const PANEL: Text = Text("Panel", "Panneau");
const MIDDLE: f32 = TITLEBAR / 2.0;
const TEXT: f32 = 14.0;

/// The buttons above the list.
pub fn tools(ui: &Ui, view: &View, sidebar: &mut Sidebar, (back, forth): (bool, bool), orders: &mut Vec<Order>) {
    let (set, words, [lights, _]) = (view.set, view.set.words, bar::room(view.set.ctx));
    let mut button = |x, mark, name, on, order| {
        if icon_button(ui, set, pos2(x, MIDDLE), mark, 16.0, name, on) {
            orders.push(order);
        }
    };
    let end = sidebar.kept.side();
    button(lights + 24.0, icon::ARROW_LEFT, words.say(BACK), back, Order::Back);
    button(lights + 58.0, icon::ARROW_RIGHT, words.say(FORWARD), forth, Order::Forward);
    button(end - 84.0, icon::SEARCH, words.say(SEARCH), true, Order::Seek(Sought::Conversation));
    if view.store.shows(Control::AddProject) {
        button(end - 50.0, icon::FOLDER_PLUS, words.say(ADD_PROJECT), true, Order::Browse(None));
    }
    if let Some(next) = view.next() {
        button(end - 16.0, icon::PLUS, words.say(NEW_CONVERSATION), true, Order::Show(next));
    }
    let options =
        menu::small(ui, set, Id::unique("options"), pos2(end - 118.0, MIDDLE), icon::FILTER, words.say(DISPLAY));
    sidebar.options(&options, view, orders);
}

/// The button that shows the list or puts it out of the way, then where one is: `project / conversation`, or
/// `conversation / subagent`.
pub fn place(ui: &mut Ui, view: &View, sidebar: &mut Sidebar, page: Rect, orders: &mut Vec<Order>) {
    let (set, theme) = (view.set, view.set.theme);
    let [lights, buttons] = bar::room(set.ctx);
    // Nothing is above the page but the bar, when the list is hidden.
    let start = page.left().max(lights);
    let panel = if sidebar.kept.hidden { icon::PANEL_OPEN } else { icon::PANEL_CLOSE };
    if icon_button(ui, set, pos2(start + 22.0, MIDDLE), panel, 16.0, set.words.say(SIDEBAR), true) {
        sidebar.kept.hidden = !sidebar.kept.hidden;
    }
    // The button of the panel stays where it is when the page makes room for it.
    let edge = ui.ctx().content_rect().right() - buttons.max(FRAME_GAP) - 22.0;
    let end = page.right().min(edge - 12.0) - 12.0;
    if view.shown == Shown::Incidents {
        let name = set.line(set.words.say(INCIDENTS), Theme::text(Face::Text, TEXT, theme.foreground), 260.0);
        ui.painter().galley(pos2(start + 47.0, MIDDLE - name.size().y / 2.0), name, theme.foreground);
    }
    let Shown::Thread(thread) = view.shown else {
        return crate::home::incognito(ui, view, edge + 17.0, orders);
    };
    if let Some(here) = view.mochi() {
        return mochis::head::show(ui, view, &here, sidebar, (start + 47.0, end, edge), orders);
    }
    if icon_button(ui, set, pos2(edge, MIDDLE), icon::SIDE_OPEN, 16.0, set.words.say(PANEL), true) {
        orders.push(Order::Panel(Wish::Toggle));
    }
    let Some(thread) = view.store.thread(thread) else {
        return;
    };
    let end = crate::home::private(ui, view, end);
    let left = above(ui, view, thread, sidebar, start + 47.0, orders);
    let line = |right: f32| Rect::from_min_max(pos2(left, MIDDLE - 12.0), pos2(right, MIDDLE + 12.0));
    if let Some(name) = sidebar.naming.as_mut().filter(|name| name.what == Named::Title(thread.id)) {
        let place = line((left + 420.0).min(end));
        if name.field(ui, set, place, FontId::new(TEXT, Face::Title.into()), orders) {
            sidebar.naming = None;
        }
        return;
    }
    let title = set.line(&thread.title, Theme::text(Face::Title, TEXT, theme.foreground), f32::INFINITY);
    let place = line((left + title.size().x).min(end - 34.0));
    let ground = Rect::from_min_max(place.min - vec2(7.0, 4.0), place.max + vec2(44.0, 4.0));
    let pressed = press(ui, Id::unique("title"), ground, &thread.title, Look::Bare, theme);
    cut::line(ui, title, place, theme.frame);
    let chevron = set.icon(icon::CHEVRON_DOWN, 14.0, theme.foreground);
    ui.painter().galley(pos2(place.right() + 24.0, MIDDLE - chevron.size().y / 2.0), chevron, theme.foreground);
    menu::under(&pressed, |ui| menu::conversation(ui, view, thread, Named::Title(thread.id), orders));
    let end = chips::show(ui, view, thread, end, orders);
    wait(ui, view, thread, Rect::from_min_max(pos2(place.right() + 54.0, 0.0), pos2(end, TITLEBAR)));
}

/// What it is part of: its parent, which it leads to, or its project, which leads to its line of the list.
fn above(ui: &Ui, view: &View, thread: &Thread, sidebar: &mut Sidebar, mut left: f32, orders: &mut Vec<Order>) -> f32 {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let parent = thread.parent_thread_id.and_then(|id| view.store.thread(id));
    let project = thread.project_id.and_then(|id| view.store.project(id));
    let mut text = |text: &str, ink| {
        let galley = set.line(text, Theme::text(Face::Text, TEXT, ink), 260.0);
        let place = Rect::from_min_size(pos2(left, MIDDLE - galley.size().y / 2.0), galley.size());
        ui.painter().galley(place.min, galley, ink);
        left = place.right() + 11.0;
        place
    };
    // Under the pointer the ground is light: the words stay on it.
    let way = |place: Rect, name: &str| {
        press(ui, Id::unique("above"), place.expand2(vec2(6.0, 6.0)), name, Look::Bare, theme).on_hover_text(name)
    };
    if thread.agent_session_id.is_some() {
        text("Mochis", theme.foreground);
    } else if let Some(parent) = parent {
        if way(text(&parent.title, theme.foreground), &format!("{}: {}", words.say(PARENT), parent.title)).clicked() {
            orders.push(Order::Show(Shown::Thread(parent.id)));
        }
    } else if let Some(project) = project {
        if way(text(&project.name, theme.foreground), &words.fill(TO_LIST, &project.name)).clicked() {
            sidebar.kept.hidden = false;
            if let Some(line) = sidebar.land(view) {
                ui.memory_mut(|memory| memory.request_focus(line));
            }
        }
    } else {
        return left;
    }
    text("/", theme.muted);
    left
}

/// What the conversation in view waits for, and since when.
fn wait(ui: &Ui, view: &View, thread: &Thread, room: Rect) {
    let (set, theme) = (view.set, view.set.theme);
    let row = Row::one(view.store, thread);
    let (what, since) = match (view.store.request(thread.id), row.state, row.since) {
        (Some(Request::Question(asked)), ..) => (asked.text.clone(), asked.created_at),
        (Some(Request::Permission(asked)), ..) => (asks::call(asked), asked.created_at),
        (Some(asked @ Request::Window(..)), ..) => (asks::about(set.words, asked), asked.since()),
        (None, State::Awaits(Awaited::Crew), Some(since)) => (set.words.crew(row.crew, false), since),
        (None, State::Awaits(_), Some(since)) => (set.words.state(row.state).unwrap_or_default().into(), since),
        (None, ..) => return,
    };
    set.ctx.request_repaint_after_secs(1.0);
    let time = meta(set, elapsed(set.words, since, Time::now()), theme.muted);
    let what = meta(set, what, theme.muted);
    let width = what.size().x.min(room.width() * 0.32).min(room.width() - time.size().x - 8.0);
    if width < 40.0 {
        return;
    }
    let place = Rect::from_min_size(room.min, vec2(width, TITLEBAR));
    cut::line(ui, what, place, theme.frame);
    ui.painter().galley(pos2(place.right() + 8.0, MIDDLE - time.size().y / 2.0), time, theme.muted);
}
