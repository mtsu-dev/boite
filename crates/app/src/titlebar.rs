//! The bar of the window: where one was, what the list shows, what can be begun, and the conversation in view.

mod chips;
pub mod follow;

use crate::{
    app::{Order, Shown, View},
    asks, cut,
    desk::bar,
    foot,
    habits::Control,
    incidents::INCIDENTS,
    menu,
    mochis::{self, head::At},
    naming::Named,
    order::{Awaited, Row, State},
    panel::Wish,
    search::Sought,
    sheet::{Look, Setter, meta, press, told_button},
    sidebar::Sidebar,
    store::Request,
    texts::{ACTIONS_OF, ACTIVITY, ADD_PROJECT, BACK, DISPLAY, FILTERS, FORWARD, NEW_CONVERSATION, RENAME, Text},
    theme::{FRAME_GAP, Face, RADIUS_MD, TEXT_META, TITLEBAR, Theme, icon},
    times::elapsed,
};
use api::{Time, questions::told, threads::Thread};
use egui::{FontId, Id, Pos2, Rect, Response, Ui, pos2, vec2};

const SIDEBAR: Text = Text("Toggle the sidebar", "Afficher ou masquer la barre latérale");
pub const SEARCH: Text = Text("Search", "Rechercher");
const PARENT: Text = Text("Parent conversation", "Conversation principale");
const TO_LIST: Text = Text("Back to the {} conversations", "Revenir aux conversations de {}");
const PANEL: Text = Text("Panel", "Panneau");
const PANEL_HINT: Text = Text(
    "Panels: this conversation's changes, files, browser and tools, beside the chat",
    "Panneaux : modifications, fichiers, navigateur et outils de cette conversation, à côté de la discussion",
);
const MIDDLE: f32 = TITLEBAR / 2.0;
/// A list as wide as this has room for a word above it.
const WORDED: f32 = 320.0;
const TEXT: f32 = 14.0;
/// What a name has at least.
const LEAST: f32 = 100.0;

/// The buttons above the list.
pub fn tools(ui: &Ui, view: &View, sidebar: &mut Sidebar, (back, forth): (bool, bool), orders: &mut Vec<Order>) {
    let (set, words, [lights, _]) = (view.set, view.set.words, bar::room(view.set.ctx));
    let button = |orders: &mut Vec<Order>, x, mark, (name, key), on, order| {
        let hint = view.store.chords.hint(name, key, words.french);
        if told_button(ui, set, pos2(x, MIDDLE), (mark, 16.0), (name, &hint), on) {
            orders.push(order);
        }
    };
    let end = sidebar.side();
    button(orders, lights + 24.0, icon::ARROW_LEFT, (words.say(BACK), ""), back, Order::Back);
    button(orders, lights + 58.0, icon::ARROW_RIGHT, (words.say(FORWARD), ""), forth, Order::Forward);
    let search = (words.say(SEARCH), "palette");
    button(orders, end - 84.0, icon::SEARCH, search, true, Order::Seek(Sought::Conversation));
    if view.store.shows(Control::AddProject) {
        let at = pos2(end - 50.0, MIDDLE);
        let add = menu::small(ui, set, Id::unique("add project"), at, icon::FOLDER_PLUS, words.say(ADD_PROJECT));
        if add.clicked() {
            orders.push(Order::Browse(None));
        }
        menu::put_away(ui, view, &add, Control::AddProject, orders);
    }
    if let Some(next) = view.next() {
        let new = (words.say(NEW_CONVERSATION), "new-thread");
        button(orders, end - 16.0, icon::PLUS, new, true, Order::Show(next));
    }
    let options = filter(ui, set, pos2(end - 102.0, MIDDLE), end - lights >= WORDED);
    sidebar.options(&options, view, orders);
}

/// What sorts the list: the one button of these that has its word where there is room, as nothing else says what its
/// sign does.
fn filter(ui: &Ui, set: &Setter, right: Pos2, has_word: bool) -> Response {
    let theme = set.theme;
    let word = |ink| set.line(set.words.say(FILTERS), Theme::text(Face::Medium, TEXT_META, ink), f32::INFINITY);
    let wide = if has_word { word(theme.muted).size().x + 35.0 } else { 32.0 };
    let place = Rect::from_min_max(pos2(right.x - wide, MIDDLE - 16.0), right).with_max_y(MIDDLE + 16.0);
    let pressed = press(ui, Id::unique("options"), place, set.words.say(DISPLAY), Look::Bare, theme);
    let ink = if pressed.hovered() { theme.foreground } else { theme.muted };
    let sign = set.icon(icon::FILTER, 16.0, ink);
    let left = place.left() + if has_word { 7.0 } else { (wide - sign.size().x) / 2.0 };
    ui.painter().galley(pos2(left, MIDDLE - sign.size().y / 2.0), sign, ink);
    if has_word {
        let word = word(ink);
        ui.painter().galley(pos2(place.left() + 28.0, MIDDLE - word.size().y / 2.0), word, ink);
    }
    pressed.on_hover_text(set.words.say(DISPLAY))
}

/// The button that shows the list or puts it out of the way, then where one is: `project / conversation`, or
/// `conversation / subagent`.
pub fn place(ui: &mut Ui, view: &View, sidebar: &mut Sidebar, page: Rect, orders: &mut Vec<Order>) {
    let (set, theme) = (view.set, view.set.theme);
    let [lights, buttons] = bar::room(set.ctx);
    // Nothing is above the page but the bar, when the list is hidden.
    let start = page.left().max(lights);
    let away = sidebar.is_away(view.machines);
    let panel = if away { icon::PANEL_OPEN } else { icon::PANEL_CLOSE };
    let name = set.words.say(SIDEBAR);
    let hint = view.store.chords.hint(name, "sidebar", set.words.french);
    if !sidebar.is_bare(view.machines)
        && told_button(ui, set, pos2(start + 22.0, MIDDLE), (panel, 16.0), (name, &hint), true)
    {
        sidebar.turn(view.machines);
    }
    // The button of the panel stays where it is when the page makes room for it.
    let edge = ui.ctx().content_rect().right() - buttons.max(FRAME_GAP) - 22.0;
    let edge = if away { foot::above(ui, view, pos2(edge, MIDDLE), orders) } else { edge };
    let end = page.right().min(edge - 12.0) - 12.0;
    let page = match view.shown {
        Shown::Activity => Some(ACTIVITY),
        Shown::Incidents => Some(INCIDENTS),
        Shown::People => Some(crate::people::CONTACTS),
        _ => None,
    };
    if let Some(page) = page {
        let name = set.line(set.words.say(page), Theme::text(Face::Text, TEXT, theme.foreground), 260.0);
        ui.painter().galley(pos2(start + 47.0, MIDDLE - name.size().y / 2.0), name, theme.foreground);
    }
    let Shown::Thread(thread) = view.shown else {
        return crate::home::incognito(ui, view, pos2(edge + 17.0, MIDDLE), orders);
    };
    if let Some(here) = view.mochi() {
        return mochis::head::show(
            ui,
            view,
            &here,
            sidebar,
            At { left: start + 47.0, end, edge, middle: MIDDLE },
            orders,
        );
    }
    side(ui, view, pos2(edge, MIDDLE), sidebar.kept.panel.is_open(thread), orders);
    let Some(thread) = view.store.thread(thread) else {
        return;
    };
    // What goes on around it stays beside that button, over the panel once there is one.
    let whole = end - start;
    let around = chips::show(ui, view, thread, edge - 24.0, orders);
    let end = end.min(crate::home::private(ui, view, pos2(around, MIDDLE)));
    let left = above(ui, view, thread, sidebar, (start + 47.0, end), orders);
    let line = |right: f32| Rect::from_min_max(pos2(left, MIDDLE - 12.0), pos2(right, MIDDLE + 12.0));
    if let Some(name) = sidebar.naming.as_mut().filter(|name| name.what == Named::Title(thread.id)) {
        let place = line((left + 420.0).min(end).max(left + LEAST));
        if name.field(ui, set, place, FontId::new(TEXT, Face::Title.into()), orders) {
            sidebar.naming = None;
        }
        return;
    }
    // What else is there may leave it no room.
    if end - 47.0 <= left {
        return;
    }
    let title = set.line(&thread.title, Theme::text(Face::Title, TEXT, theme.foreground), f32::INFINITY);
    let place = line((left + title.size().x.min(whole * 0.6)).min(end - 47.0));
    let ground = place.expand2(vec2(7.0, 3.0));
    let pressed = press(ui, Id::unique("title"), ground, &thread.title, Look::Bare, theme);
    cut::line(ui, title, place);
    menu::beside(ui, &pressed, |ui| menu::conversation(ui, view, thread, Named::Title(thread.id), orders));
    if pressed.on_hover_text(set.words.say(RENAME)).clicked() {
        orders.push(Order::Name(Named::Title(thread.id), thread.title.clone()));
    }
    let center = pos2(place.right() + 31.0, MIDDLE);
    let more = Rect::from_center_size(center, vec2(32.0, 32.0));
    let more =
        press(ui, Id::unique("what a title does"), more, &set.words.fill(ACTIONS_OF, &thread.title), Look::Bare, theme);
    let chevron = set.icon(icon::CHEVRON_DOWN, 16.0, theme.foreground);
    ui.painter().galley(center - chevron.size() / 2.0, chevron, theme.foreground);
    menu::about(&more, &thread.title, |ui| menu::conversation(ui, view, thread, Named::Title(thread.id), orders));
    wait(ui, view, thread, Rect::from_min_max(pos2(place.right() + 55.0, 0.0), pos2(end, TITLEBAR)), whole);
}

/// The button of the panel, lit while that is open.
fn side(ui: &Ui, view: &View, center: Pos2, is_open: bool, orders: &mut Vec<Order>) {
    let (theme, words, name) = (view.set.theme, view.set.words, view.set.words.say(PANEL));
    if is_open {
        ui.painter().rect_filled(Rect::from_center_size(center, vec2(30.0, 30.0)), RADIUS_MD, theme.active);
    }
    let pressed = menu::bare(ui, view.set, Id::unique("panel"), center, icon::PANEL_RIGHT, name);
    ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_expanded(is_open));
    if pressed.on_hover_text(view.store.chords.hint(words.say(PANEL_HINT), "panel", words.french)).clicked() {
        orders.push(Order::Panel(Wish::Toggle));
    }
}

/// What it is part of: its parent, which it leads to, or its project, which leads to its line of the list.
fn above(
    ui: &Ui,
    view: &View,
    thread: &Thread,
    sidebar: &mut Sidebar,
    (mut left, end): (f32, f32),
    orders: &mut Vec<Order>,
) -> f32 {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let parent = thread.parent_thread_id.and_then(|id| view.store.thread(id));
    let project = thread.project_id.and_then(|id| view.store.project(id));
    // Where there is room for one of them alone, that is its own name.
    if end - left < LEAST {
        return left;
    }
    let most = (end - left) * 0.3;
    let mut text = |text: &str, face, ink| {
        let galley = set.line(text, Theme::text(face, TEXT, ink), most);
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
        text("Mochis", Face::Medium, theme.muted);
    } else if let Some(parent) = parent {
        if way(text(&parent.title, Face::Medium, theme.muted), &format!("{}: {}", words.say(PARENT), parent.title))
            .clicked()
        {
            orders.push(Order::Show(Shown::Thread(parent.id)));
        }
    } else if let Some(project) = project {
        if way(text(&project.name, Face::Medium, theme.muted), &words.fill(TO_LIST, &project.name)).clicked() {
            sidebar.kept.hidden = false;
            if let Some(line) = sidebar.land(view) {
                ui.memory_mut(|memory| memory.request_focus(line));
            }
        }
    } else {
        return left;
    }
    if view.machines.tells(view.seat) {
        text(view.machines.name(view.seat), Face::Text, theme.muted);
    }
    // A field in the place of the name needs nothing before it.
    if !sidebar.naming.as_ref().is_some_and(|name| name.what == Named::Title(thread.id)) {
        text("/", Face::Text, theme.subtle);
    }
    left
}

/// What a conversation waits for, and since when.
fn awaited(view: &View, thread: &Thread, row: &Row) -> Option<(String, Time)> {
    let words = view.set.words;
    Some(match (view.store.request(thread.id), row.state, row.since) {
        (Some(Request::Question(asked)), ..) => (told::head(&asked.text), asked.created_at),
        (Some(Request::Permission(asked)), ..) => (asks::call(asked), asked.created_at),
        (Some(asked @ Request::Window(..)), ..) => (asks::about(words, asked), asked.since()),
        (None, State::Awaits(Awaited::Crew), Some(since)) => (words.subagents(row.crew), since),
        (None, State::Awaits(_), Some(since)) => (words.state(row.state).unwrap_or_default().into(), since),
        (None, ..) => return None,
    })
}

/// What the conversation in view waits for, and since when, in a third of the bar.
fn wait(ui: &Ui, view: &View, thread: &Thread, room: Rect, whole: f32) {
    let (set, theme) = (view.set, view.set.theme);
    let Some((what, since)) = awaited(view, thread, &Row::one(view.store, thread)) else {
        return;
    };
    set.ctx.request_repaint_after_secs(1.0);
    let time = meta(set, elapsed(set.words, since, Time::now()), theme.muted);
    let what = meta(set, what, theme.muted);
    let width = what.size().x.min(whole * 0.45 - time.size().x - 8.0).min(room.width() - time.size().x - 8.0);
    if width < 40.0 {
        return;
    }
    let place = Rect::from_min_size(room.min, vec2(width, TITLEBAR));
    cut::line(ui, what, place);
    ui.painter().galley(pos2(place.right() + 8.0, MIDDLE - time.size().y / 2.0), time, theme.muted);
}
