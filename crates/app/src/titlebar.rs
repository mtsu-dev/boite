//! The bar of the window: where one was, what the list shows, what can be begun, and the conversation in view.

use crate::{
    app::{Order, Shown, View},
    asks, cut, menu, mochis,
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
const PANEL: Text = Text("Panel", "Panneau");
const MIDDLE: f32 = TITLEBAR / 2.0;
const TEXT: f32 = 14.0;

/// The buttons above the list.
pub fn tools(ui: &Ui, view: &View, sidebar: &mut Sidebar, (back, forth): (bool, bool), orders: &mut Vec<Order>) {
    let (set, words) = (view.set, view.set.words);
    let mut button = |x, mark, name, on, order| {
        if icon_button(ui, set, pos2(x, MIDDLE), mark, 16.0, name, on) {
            orders.push(order);
        }
    };
    button(24.0, icon::ARROW_LEFT, words.say(BACK), back, Order::Back);
    button(58.0, icon::ARROW_RIGHT, words.say(FORWARD), forth, Order::Forward);
    button(228.0, icon::SEARCH, words.say(SEARCH), true, Order::Seek(Sought::Conversation));
    button(262.0, icon::FOLDER_PLUS, words.say(ADD_PROJECT), true, Order::Browse(None));
    if let Some(next) = view.next() {
        button(296.0, icon::PLUS, words.say(NEW_CONVERSATION), true, Order::Show(next));
    }
    let options = menu::small(ui, set, Id::unique("options"), pos2(194.0, MIDDLE), icon::FILTER, words.say(DISPLAY));
    sidebar.options(&options, set);
}

/// The button that shows the list or puts it out of the way, then where one is: `project / conversation`, or
/// `conversation / subagent`.
pub fn place(ui: &mut Ui, view: &View, sidebar: &mut Sidebar, page: Rect, orders: &mut Vec<Order>) {
    let (set, theme) = (view.set, view.set.theme);
    let panel = if sidebar.kept.hidden { icon::PANEL_OPEN } else { icon::PANEL_CLOSE };
    if icon_button(ui, set, pos2(page.left() + 22.0, MIDDLE), panel, 16.0, set.words.say(SIDEBAR), true) {
        sidebar.kept.hidden = !sidebar.kept.hidden;
    }
    // The button of the panel stays where it is when the page makes room for it.
    let edge = ui.ctx().content_rect().right() - FRAME_GAP - 22.0;
    let end = page.right().min(edge - 12.0) - 12.0;
    let Shown::Thread(thread) = view.shown else {
        return;
    };
    if let Some(here) = view.mochi() {
        return mochis::head::show(ui, view, &here, sidebar, (page.left() + 47.0, end, edge), orders);
    }
    if icon_button(ui, set, pos2(edge, MIDDLE), icon::SIDE_OPEN, 16.0, set.words.say(PANEL), true) {
        orders.push(Order::Panel(Wish::Toggle));
    }
    let Some(thread) = view.store.thread(thread) else {
        return;
    };
    let mut left = page.left() + 47.0;
    let parent = thread.parent_thread_id.and_then(|id| view.store.thread(id)).map(|parent| &*parent.title);
    let project = thread.project_id.and_then(|id| view.store.project(id)).map(|project| &*project.name);
    let of = if thread.agent_session_id.is_some() { Some("Mochis") } else { parent.or(project) };
    for text in of.into_iter().flat_map(|name| [name, "/"]) {
        let ink = if text == "/" { theme.muted } else { theme.foreground };
        let galley = set.line(text, Theme::text(Face::Text, TEXT, ink), 260.0);
        let width = galley.size().x;
        ui.painter().galley(pos2(left, MIDDLE - galley.size().y / 2.0), galley, ink);
        left += width + 11.0;
    }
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
    wait(ui, view, thread, Rect::from_min_max(pos2(place.right() + 54.0, 0.0), pos2(end, TITLEBAR)));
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
