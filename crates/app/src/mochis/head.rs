//! The bar over the conversation of a mochi: its face, its name, how it stands or what wakes it next, what can be done
//! with it, and the doors to what stands beside.

use super::{
    Here, MOCHIS, What, afresh, builtin, merge, moves,
    step::{self, FAILED, NEEDS_ACCOUNT, QUEUED},
};
use crate::{
    app::{Order, View},
    asks, cut,
    desk::sure::Sure,
    export, menu,
    naming::Named,
    order::{Row, State},
    panel::{Surface, Wish},
    phone,
    portraits::Stand,
    sheet::{Look, Setter, meta, press},
    sidebar::Sidebar,
    state,
    texts::{
        ACTIONS_OF, ARCHIVE, ARCHIVED, FIND_HERE, PAUSE, PAUSED, RENAME, RESTORE, RESUME, SETTINGS, SETTINGS_OF, Text,
        WORKS,
    },
    theme::{Face, RADIUS_MD, TEXT_META, Theme, icon},
    times::elapsed,
    words::Words,
};
use api::{
    MochiId, Time,
    mochis::{Profile, Save, SaveParams, Standing},
};
use egui::{FontId, Id, Rect, Role, Sense, Ui, WidgetInfo, pos2, text::LayoutJob, vec2};
use serde_json::{Map, Value, json};

const TEXT: f32 = 14.0;
const FACE: f32 = 11.0;
pub const BRAIN: Text = Text("Brain", "Cerveau");
const ARCHIVE_IT: Text = Text("Archive \"{}\"?", "Archiver «\u{a0}{}\u{a0}»\u{a0}?");
const ARCHIVE_BODY: Text = Text(
    "Archiving stops this mochi and removes it from the list. Its conversation stays readable in Archived conversations, in Settings, General, where Restore brings it back. Type its current name exactly to confirm.",
    "L’archivage arrête ce mochi et le retire de la liste. Sa conversation reste lisible dans Conversations archivées, dans Réglages, Général, où Restaurer le ramène. Saisissez son nom actuel exactement pour confirmer.",
);
const ITS_NAME: Text = Text("Mochi name", "Nom du mochi");
const WAITS: Text = Text("Waiting for you: {}", "Vous attend\u{a0}: {}");
const TO_MOCHIS: Text = Text("Back to the mochi list", "Revenir à la liste des mochis");
const RESTS: Text = Text("Idle", "Au repos");

/// Some fields of a mochi are another value.
pub fn put(here: &Here, value: Value) -> Order {
    change(here.profile.id, here.profile.revision, value)
}

/// The same of one that was read as it was then.
pub fn change(id: MochiId, revision: u64, value: Value) -> Order {
    Order::tell::<Save>(SaveParams { id: Some(id), expected_revision: Some(revision), value: fields(value) })
}

/// What a `json!` of several fields has in it.
pub fn fields(value: Value) -> Map<String, Value> {
    if let Value::Object(fields) = value { fields } else { Map::new() }
}

/// Where it stands in the bar: from the left to where the doors end, then to their last, and the middle of the line.
#[derive(Clone, Copy)]
pub struct At {
    pub left: f32,
    pub end: f32,
    pub edge: f32,
    pub middle: f32,
}

/// Draws all of the bar after the button of the list, up to the edge of the window.
pub fn show(ui: &mut Ui, view: &View, here: &Here, sidebar: &mut Sidebar, at: At, orders: &mut Vec<Order>) {
    let middle = at.middle;
    let end = doors(ui, view, here, sidebar, at, orders);
    let left = if sidebar.is_away(view.machines) { crumb(ui, view, sidebar, (at.left, middle)) } else { at.left };
    if let Some(naming) =
        sidebar.naming.as_mut().filter(|naming| naming.what == Named::Mochi(here.profile.id, here.profile.revision))
    {
        let place = Rect::from_min_max(pos2(left + 34.0, middle - 12.0), pos2((left + 420.0).min(end), middle + 12.0));
        if naming.field(ui, view.set, place, FontId::new(TEXT, Face::Title.into()), orders) {
            sidebar.naming = None;
        }
        return;
    }
    let right = who(ui, view, here, (left, end, middle), orders);
    let words = view.set.words.fill(ACTIONS_OF, &here.profile.own.name);
    let more = pos2(right + 16.0, middle);
    let more = menu::small(ui, view.set, Id::unique("mochi menu"), more, icon::CHEVRON_DOWN, &words);
    menu::under(&more, |ui| choices(ui, view, here, orders));
}

/// The way back to the list while it is put away. Gives where the rest begins.
fn crumb(ui: &mut Ui, view: &View, sidebar: &mut Sidebar, (left, middle): (f32, f32)) -> f32 {
    let (set, theme) = (view.set, view.set.theme);
    let name = set.line(set.words.say(MOCHIS), Theme::text(Face::Medium, TEXT, theme.muted), f32::INFINITY);
    let place = Rect::from_min_size(pos2(left - 6.0, middle - 15.0), vec2(name.size().x + 12.0, 30.0));
    let back = press(ui, Id::unique("mochi list"), place, set.words.say(TO_MOCHIS), Look::Bare, theme);
    ui.painter().galley(pos2(left, middle - name.size().y / 2.0), name, theme.muted);
    if back.on_hover_text(set.words.say(TO_MOCHIS)).clicked() {
        sidebar.kept.hidden = false;
        if let Some(line) = sidebar.land(view) {
            ui.memory_mut(|memory| memory.request_focus(line));
        }
    }
    let slash = set.line("/", Theme::text(Face::Text, TEXT, theme.subtle), f32::INFINITY);
    let at = place.right() + 2.0;
    ui.painter().galley(pos2(at, middle - slash.size().y / 2.0), slash.clone(), theme.subtle);
    at + slash.size().x + 9.0
}

/// Its face, its name and how it stands: a click on them opens its settings. Gives where they end.
fn who(ui: &mut Ui, view: &View, here: &Here, (left, end, middle): (f32, f32, f32), orders: &mut Vec<Order>) -> f32 {
    let (set, theme, name) = (view.set, view.set.theme, &here.profile.own.name);
    let row = view.store.thread(here.thread).map(|thread| Row::one(view.store, thread));
    let stands = row.as_ref().map_or(State::Rests, |row| row.state);
    let title = set.line(name, Theme::text(Face::Title, TEXT, theme.foreground), 260.0);
    let (live, time) = live(view, here, stands, row.and_then(|row| row.since));
    let ink = if stands == State::Works { theme.foreground } else { theme.muted };
    let live = set.line(live, Theme::text(Face::Text, 12.5, ink), f32::INFINITY);
    let time = time.map(|time| meta(set, format!("· {time}"), theme.subtle));
    let marked = matches!(stands, State::Works | State::Waits | State::Failed);
    let after_name = pos2(left + 34.0 + title.size().x + 8.0, middle);
    let ships = builtin::wide(set, here.profile);
    let from = after_name.x + 2.0 + ships + if marked { 16.0 } else { 0.0 };
    let after = time.as_ref().map_or(0.0, |time| time.size().x + 6.0);
    let wide = live.size().x.min(end - from - after - 40.0).max(0.0);
    let ground = Rect::from_min_max(pos2(left - 6.0, middle - 16.0), pos2(from + wide + after + 6.0, middle + 16.0));
    let settings = set.words.fill(SETTINGS_OF, name);
    if press(ui, Id::unique("mochi settings"), ground, &settings, Look::Bare, theme).clicked() {
        orders.push(Order::Mochi(Some(What::Settings(here.profile.id))));
    }
    let portrait = view.store.mochis.iter().find(|mochi| mochi.id == here.profile.id).map(|mochi| &mochi.portrait);
    let stand = Stand { state: stands, asleep: !here.is_up(), lit: true, round: FACE };
    orders.extend(portrait.and_then(|own| own.show(ui, set, pos2(left + 13.0, middle), stand)).map(Order::Portrait));
    ui.painter().galley(pos2(left + 34.0, middle - title.size().y / 2.0), title, theme.foreground);
    builtin::badge(ui, set, here.profile, after_name);
    if marked {
        state::mark(ui, set, stands, pos2(from - 10.0, middle));
    }
    let line = Rect::from_center_size(pos2(from + wide / 2.0, middle), vec2(wide, live.size().y));
    let said = ui.interact(line, Id::unique("mochi stands"), Sense::hover());
    said.widget_info(|| WidgetInfo::labeled(Role::Label, true, live.text()));
    cut::line(ui, live, line);
    if let Some(time) = time {
        ui.painter().galley(pos2(from + wide + 6.0, middle - time.size().y / 2.0), time, theme.subtle);
    }
    ground.right()
}

/// The same on a phone, on two lines: its name over how it stands. When it wakes may take a line more.
pub fn narrow(
    ui: &mut Ui,
    view: &View,
    here: &Here,
    sidebar: &mut Sidebar,
    (left, right, middle): (f32, f32, f32),
    orders: &mut Vec<Order>,
) {
    let (set, theme, name) = (view.set, view.set.theme, &here.profile.own.name);
    let text = left + 40.0;
    let own = Named::Mochi(here.profile.id, here.profile.revision);
    if let Some(naming) = sidebar.naming.as_mut().filter(|naming| naming.what == own) {
        let place = Rect::from_min_max(pos2(text, middle - 14.0), pos2(right, middle + 14.0));
        if naming.field(ui, set, place, FontId::new(16.0, Face::Title.into()), orders) {
            sidebar.naming = None;
        }
        return;
    }
    let row = view.store.thread(here.thread).map(|thread| Row::one(view.store, thread));
    let stands = row.as_ref().map_or(State::Rests, |row| row.state);
    let (live, time) = live(view, here, stands, row.and_then(|row| row.since));
    let ground = Rect::from_min_max(pos2(left - 4.0, middle - 24.0), pos2(right, middle + 24.0));
    let settings = set.words.fill(SETTINGS_OF, name);
    let pressed = press(ui, Id::unique("mochi settings"), ground, &settings, Look::Bare, theme);
    ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_description(&*live));
    if pressed.clicked() {
        orders.push(Order::Mochi(Some(What::Settings(here.profile.id))));
    }
    let portrait = view.store.mochis.iter().find(|mochi| mochi.id == here.profile.id).map(|mochi| &mochi.portrait);
    let stand = Stand { state: stands, asleep: !here.is_up(), lit: true, round: 16.0 };
    orders.extend(portrait.and_then(|own| own.show(ui, set, pos2(left + 16.0, middle), stand)).map(Order::Portrait));
    let marked = matches!(stands, State::Works | State::Waits | State::Failed);
    let from = text + if marked { 18.0 } else { 0.0 };
    let time = time.map(|time| meta(set, format!("· {time}"), theme.subtle));
    let room = right - from - time.as_ref().map_or(0.0, |time| time.size().x + 6.0);
    let mut format = Theme::text(Face::Text, 13.0, if stands == State::Works { theme.foreground } else { theme.muted });
    format.line_height = Some(15.6);
    let mut said = LayoutJob::single_section(live, format);
    let is_long = matches!(stands, State::New | State::Rests);
    (said.wrap.max_width, said.wrap.max_rows) = (room.max(24.0), if is_long { 2 } else { 1 });
    let said = set.job(said);
    let ships = builtin::wide(set, here.profile);
    let title = set.line(name, Theme::text(Face::Title, 15.0, theme.foreground), (right - text - ships).max(24.0));
    let top = middle - (19.0 + said.size().y) / 2.0;
    builtin::badge(ui, set, here.profile, pos2(text + title.size().x + 8.0, top + 9.5));
    ui.painter().galley(pos2(text, top + 9.5 - title.size().y / 2.0), title, theme.foreground);
    let line = top + 19.0;
    if marked {
        state::mark(ui, set, stands, pos2(text + 6.0, line + 7.8));
    }
    let after = pos2(from + said.size().x + 6.0, line + 7.8);
    ui.painter().galley(pos2(from, line), said, theme.muted);
    if let Some(time) = time {
        ui.painter().galley(after - vec2(0.0, time.size().y / 2.0), time, theme.subtle);
    }
}

/// What it does this second and for how long, what it waits for, or when it wakes.
fn live(view: &View, here: &Here, stands: State, since: Option<Time>) -> (String, Option<String>) {
    let words = view.set.words;
    let clock = |since| {
        view.set.ctx.request_repaint_after_secs(1.0);
        elapsed(words, since, Time::now())
    };
    let own = &here.profile.own;
    let has_account = view.store.accounts.iter().any(|account| account.id == own.selection.account_id);
    let line = match stands {
        State::Failed | State::Stopped | State::New | State::Rests if !has_account => words.say(NEEDS_ACCOUNT).into(),
        State::Works => {
            let step = here.step(view).unwrap_or_else(|| words.say(WORKS).into());
            return (step, since.map(clock));
        }
        State::Waits => match view.store.request(here.thread) {
            Some(asked) => words.fill(WAITS, asks::about(words, asked)),
            None => words.say(step::WAITS).into(),
        },
        State::Awaits(_) => {
            return (words.state(stands).unwrap_or_default().into(), since.map(clock));
        }
        State::Queued => words.say(QUEUED).into(),
        State::Failed | State::Stopped => words.say(FAILED).into(),
        State::New | State::Rests => match (own.status, here.status.and_then(|status| status.next_wake.as_ref())) {
            (Standing::Paused, _) => words.say(PAUSED).into(),
            (Standing::Archived, _) => words.say(ARCHIVED).into(),
            (Standing::Active, Some(wake)) => words.next_wake(wake.at, &wake.label),
            (Standing::Active, None) if own.domain.is_empty() => words.say(RESTS).into(),
            (Standing::Active, None) => own.domain.clone(),
        },
    };
    (line, None)
}

/// The doors to the tabs of its side, where the button of the panel is for another conversation. Gives where they begin.
fn doors(
    ui: &Ui,
    view: &View,
    here: &Here,
    sidebar: &Sidebar,
    At { end, edge, middle, .. }: At,
    orders: &mut Vec<Order>,
) -> f32 {
    let (set, theme) = (view.set, view.set.theme);
    for (nth, surface) in [Surface::Card, Surface::Browser, Surface::Desk].into_iter().enumerate() {
        let (mark, name) = surface.door(set.words);
        let place = Rect::from_center_size(pos2(edge - 34.0 * nth as f32, middle), vec2(32.0, 32.0));
        let on = sidebar.kept.panel.shows(here.thread, &surface);
        if on {
            ui.painter().rect_filled(place, RADIUS_MD, theme.active);
        }
        let door = press(ui, Id::unique(("door", nth)), place, &name, Look::Bare, theme).on_hover_text(&name);
        door.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &name));
        let mark = set.icon(mark, 17.0, if on { theme.foreground } else { theme.muted });
        ui.painter().galley(place.center() - mark.size() / 2.0, mark, theme.muted);
        if door.clicked() {
            orders.push(Order::Panel(Wish::Key(surface)));
        }
    }
    end.min(edge - 34.0 * 3.0)
}

/// What can be done with it.
pub fn choices(ui: &mut Ui, view: &View, here: &Here, orders: &mut Vec<Order>) {
    let (set, words, profile) = (view.set, view.set.words, here.profile);
    // What opens on a phone has its name over it already.
    if !phone::is_on(ui.ctx()) {
        let name = set.line(&profile.own.name, Theme::text(Face::Title, TEXT_META, set.theme.muted), 260.0);
        let place = ui.allocate_response(vec2(212.0, 26.0), Sense::hover()).rect;
        ui.painter().galley(place.left_center() + vec2(12.0, -name.size().y / 2.0), name, set.theme.muted);
    }
    if menu::item(ui, set, icon::SEARCH, words.say(FIND_HERE)) {
        orders.push(Order::FindHere);
    }
    export::choose(ui, set, here.thread, orders);
    menu::rule(ui, set);
    if menu::item(ui, set, icon::GEAR, words.say(SETTINGS)) {
        orders.push(Order::Mochi(Some(What::Settings(profile.id))));
    }
    if menu::item(ui, set, icon::BRAIN, words.say(BRAIN)) {
        orders.push(Order::Mochi(Some(What::Brain(profile.id))));
    }
    if menu::item(ui, set, icon::PENCIL_LINE, words.say(RENAME)) {
        orders.push(Order::Name(Named::Mochi(profile.id, profile.revision), profile.own.name.clone()));
    }
    if profile.own.status == Standing::Archived {
        if menu::item(ui, set, icon::ARCHIVE, words.say(RESTORE)) {
            orders.push(put(here, json!({ "status": "active" })));
        }
        return;
    }
    afresh::item(ui, set, profile.id, orders);
    moves::items(ui, view, profile, orders);
    merge::items(ui, view, profile, orders);
    rests(ui, set, profile, orders);
    menu::rule(ui, set);
    leaves(ui, set, profile, orders);
}

/// Whether it wakes by itself.
pub fn rests(ui: &mut Ui, set: &Setter, profile: &Profile, orders: &mut Vec<Order>) {
    let words = set.words;
    let up = profile.own.status == Standing::Active;
    let (mark, does, status) = if up { (icon::PAUSE, PAUSE, "paused") } else { (icon::PLAY, RESUME, "active") };
    if menu::item(ui, set, mark, words.say(does)) {
        orders.push(change(profile.id, profile.revision, json!({ "status": status })));
    }
}

/// The way to have it out of the list, or as Boite made it.
pub fn leaves(ui: &mut Ui, set: &Setter, profile: &Profile, orders: &mut Vec<Order>) {
    let words = set.words;
    if builtin::item(ui, set, profile, orders) {
        return;
    }
    if menu::last(ui, set, icon::ARCHIVE, words.say(ARCHIVE)) {
        orders.push(archives(set.words, profile));
    }
}

/// Puts it away. It stops all it does: its name is asked for before.
pub fn archives(words: &Words, profile: &Profile) -> Order {
    let title = words.fill(ARCHIVE_IT, &profile.own.name);
    let archived = change(profile.id, profile.revision, json!({ "status": "archived" }));
    let sure = Sure::of(title, words.say(ARCHIVE_BODY).into(), ARCHIVE, archived);
    Order::Sure(Box::new(sure.once(ITS_NAME, &profile.own.name)))
}
