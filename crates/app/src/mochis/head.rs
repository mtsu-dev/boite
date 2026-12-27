//! The bar over the conversation of a mochi: its face, its name, how it stands or what wakes it next, what can be done
//! with it, and the doors to what stands beside.

use super::{Here, What, afresh, builtin, merge, moves};
use crate::{
    app::{Order, View},
    asks, cut,
    desk::sure::Sure,
    export, menu,
    naming::Named,
    order::{Row, State},
    panel::{Surface, Wish},
    portraits::Stand,
    sheet::{Look, Setter, meta, press},
    sidebar::Sidebar,
    state,
    texts::{
        ACTIONS_OF, ARCHIVE, ARCHIVED, FIND_HERE, PAUSE, PAUSED, RENAME, RESTORE, RESUME, SETTINGS, SETTINGS_OF, Text,
    },
    theme::{Face, RADIUS_MD, TEXT_META, TITLEBAR, Theme, icon},
    times::elapsed,
};
use api::{
    MochiId, Time,
    mochis::{Profile, Save, SaveParams, Standing},
};
use egui::{FontId, Id, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use serde_json::{Map, Value, json};

const MIDDLE: f32 = TITLEBAR / 2.0;
const TEXT: f32 = 14.0;
const FACE: f32 = 11.0;
pub const BRAIN: Text = Text("Brain", "Cerveau");
const ARCHIVE_IT: Text = Text("Archive \"{}\"?", "Archiver «\u{a0}{}\u{a0}»\u{a0}?");
const ARCHIVE_BODY: Text = Text(
    "Archiving stops this mochi and removes it from the list. Its conversation stays readable in Archived conversations, in Settings, General, where Restore brings it back.",
    "L’archivage arrête ce mochi et le retire de la liste. Sa conversation reste lisible dans Conversations archivées, dans Réglages, Général, où Restaurer le ramène.",
);
const NEEDS_ACCOUNT: Text = Text("Needs an account", "A besoin d’un compte");
const FAILED: Text = Text("Its last turn failed", "Son dernier tour a échoué");
const WAITS: Text = Text("Waiting for you: {}", "Vous attend\u{a0}: {}");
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

/// Draws all of the bar after the button of the list, up to the edge of the window.
pub fn show(
    ui: &mut Ui,
    view: &View,
    here: &Here,
    sidebar: &mut Sidebar,
    (left, end, edge): (f32, f32, f32),
    orders: &mut Vec<Order>,
) {
    let end = doors(ui, view, here, sidebar, (end, edge), orders);
    if let Some(naming) =
        sidebar.naming.as_mut().filter(|naming| naming.what == Named::Mochi(here.profile.id, here.profile.revision))
    {
        let place = Rect::from_min_max(pos2(left + 34.0, MIDDLE - 12.0), pos2((left + 420.0).min(end), MIDDLE + 12.0));
        if naming.field(ui, view.set, place, FontId::new(TEXT, Face::Title.into()), orders) {
            sidebar.naming = None;
        }
        return;
    }
    let right = who(ui, view, here, (left, end), orders);
    let words = view.set.words.fill(ACTIONS_OF, &here.profile.own.name);
    let more = pos2(right + 16.0, MIDDLE);
    let more = menu::small(ui, view.set, Id::unique("mochi menu"), more, icon::CHEVRON_DOWN, &words);
    menu::under(&more, |ui| choices(ui, view, here, orders));
}

/// Its face, its name and how it stands: a click on them opens its settings. Gives where they end.
fn who(ui: &mut Ui, view: &View, here: &Here, (left, end): (f32, f32), orders: &mut Vec<Order>) -> f32 {
    let (set, theme, name) = (view.set, view.set.theme, &here.profile.own.name);
    let row = view.store.thread(here.thread).map(|thread| Row::one(view.store, thread));
    let stands = row.as_ref().map_or(State::Rests, |row| row.state);
    let title = set.line(name, Theme::text(Face::Title, TEXT, theme.foreground), 260.0);
    let (live, time) = live(view, here, stands, row.and_then(|row| row.since));
    let ink = if stands == State::Works { theme.foreground } else { theme.muted };
    let live = set.line(live, Theme::text(Face::Text, 12.5, ink), f32::INFINITY);
    let time = time.map(|time| meta(set, format!("· {time}"), theme.subtle));
    let marked = matches!(stands, State::Works | State::Waits | State::Failed);
    let after_name = pos2(left + 34.0 + title.size().x + 8.0, MIDDLE);
    let ships = builtin::wide(set, here.profile);
    let from = after_name.x + 2.0 + ships + if marked { 16.0 } else { 0.0 };
    let after = time.as_ref().map_or(0.0, |time| time.size().x + 6.0);
    let wide = live.size().x.min(end - from - after - 40.0).max(0.0);
    let ground = Rect::from_min_max(pos2(left - 6.0, MIDDLE - 16.0), pos2(from + wide + after + 6.0, MIDDLE + 16.0));
    let settings = set.words.fill(SETTINGS_OF, name);
    if press(ui, Id::unique("mochi settings"), ground, &settings, Look::Bare, theme).clicked() {
        orders.push(Order::Mochi(Some(What::Settings(here.profile.id))));
    }
    let portrait = view.store.mochis.iter().find(|mochi| mochi.id == here.profile.id).map(|mochi| &mochi.portrait);
    let stand = Stand { state: stands, asleep: !here.is_up(), lit: true, round: FACE };
    orders.extend(portrait.and_then(|own| own.show(ui, set, pos2(left + 13.0, MIDDLE), stand)).map(Order::Portrait));
    ui.painter().galley(pos2(left + 34.0, MIDDLE - title.size().y / 2.0), title, theme.foreground);
    builtin::badge(ui, set, here.profile, after_name);
    if marked {
        state::mark(ui, set, stands, pos2(from - 10.0, MIDDLE));
    }
    let line = Rect::from_center_size(pos2(from + wide / 2.0, MIDDLE), vec2(wide, live.size().y));
    let said = ui.interact(line, Id::unique("mochi stands"), Sense::hover());
    said.widget_info(|| WidgetInfo::labeled(Role::Label, true, live.text()));
    cut::line(ui, live, line);
    if let Some(time) = time {
        ui.painter().galley(pos2(from + wide + 6.0, MIDDLE - time.size().y / 2.0), time, theme.subtle);
    }
    ground.right()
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
            let progress = view.store.thread(here.thread).and_then(|thread| thread.progress.as_ref());
            let step = progress.and_then(|progress| words.phase(progress.phase)).or(words.state(State::Works));
            return (step.unwrap_or_default().into(), since.map(clock));
        }
        State::Waits => match view.store.request(here.thread) {
            Some(asked) => words.fill(WAITS, asks::about(words, asked)),
            None => words.state(stands).unwrap_or_default().into(),
        },
        State::Awaits(_) => {
            return (words.state(stands).unwrap_or_default().into(), since.map(clock));
        }
        State::Queued => words.state(stands).unwrap_or_default().into(),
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
    (end, edge): (f32, f32),
    orders: &mut Vec<Order>,
) -> f32 {
    let (set, theme) = (view.set, view.set.theme);
    for (nth, surface) in [Surface::Card, Surface::Browser, Surface::Desk].into_iter().enumerate() {
        let (mark, name) = surface.door(set.words);
        let place = Rect::from_center_size(pos2(edge - 34.0 * nth as f32, MIDDLE), vec2(32.0, 32.0));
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
fn choices(ui: &mut Ui, view: &View, here: &Here, orders: &mut Vec<Order>) {
    let (set, words, profile) = (view.set, view.set.words, here.profile);
    let name = set.line(&profile.own.name, Theme::text(Face::Title, TEXT_META, set.theme.muted), 260.0);
    let place = ui.allocate_response(vec2(212.0, 26.0), Sense::hover()).rect;
    ui.painter().galley(place.left_center() + vec2(12.0, -name.size().y / 2.0), name, set.theme.muted);
    if menu::item(ui, set, icon::GEAR, words.say(SETTINGS)) {
        orders.push(Order::Mochi(Some(What::Settings(profile.id))));
    }
    if menu::item(ui, set, icon::BRAIN, words.say(BRAIN)) {
        orders.push(Order::Mochi(Some(What::Brain(profile.id))));
    }
    if menu::item(ui, set, icon::PENCIL_LINE, words.say(RENAME)) {
        orders.push(Order::Name(Named::Mochi(profile.id, profile.revision), profile.own.name.clone()));
    }
    if menu::item(ui, set, icon::SEARCH, words.say(FIND_HERE)) {
        orders.push(Order::FindHere);
    }
    export::choose(ui, set, here.thread, orders);
    menu::rule(ui, set);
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
    // It stops all it does: it is asked for once more.
    if menu::last(ui, set, icon::ARCHIVE, words.say(ARCHIVE)) {
        let title = words.fill(ARCHIVE_IT, &profile.own.name);
        let archived = change(profile.id, profile.revision, json!({ "status": "archived" }));
        let sure = Sure::of(title, words.say(ARCHIVE_BODY).into(), ARCHIVE, archived);
        orders.push(Order::Sure(Box::new(sure)));
    }
}
