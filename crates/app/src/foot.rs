//! The foot of the list: how many conversations wait for the person and how many are at work, whatever is folded above,
//! then what is newer, what is left of the subscriptions, and the settings.

mod today;

use crate::{
    activity,
    app::{HOME, Order, Shown, View},
    limits,
    order::{Row, State},
    pages::Page,
    sheet::{Look, Setter, press},
    sidebar::Sidebar,
    texts::{ACTIVITY, SETTINGS, Text},
    theme::{Face, Ground, RADIUS_MD, TEXT_META, Theme, icon},
    updates, whip,
    words::Words,
};
use api::mochis::Get;
use egui::{Color32, Galley, Id, PointerButton, Pos2, Rect, Response, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use std::sync::Arc;

pub const TALL: f32 = 32.0;
const NEEDS: Text = Text("{} needs you", "{} a besoin de vous");
const NEED: Text = Text("{} need you", "{} ont besoin de vous");
const WORKS: Text = Text("{} conversation at work", "{} conversation au travail");
const WORK: Text = Text("{} conversations at work", "{} conversations au travail");
const MOCHI: Text = Text("{} conversation or mochi at work", "{} conversation ou mochi au travail");
const MOCHIS: Text = Text("{} conversations and mochis at work", "{} conversations et mochis au travail");
const CLEAR: Text = Text(
    "middle-click to send Done by their agent to Done and clear the failures",
    "clic molette pour ranger dans Terminés ce que leur agent a fini et effacer les échecs",
);

/// What there is to count, on all the machines.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tally {
    /// What waits for the person, what contacts ask with it.
    pub needs: usize,
    /// The conversations and the mochis at work, and their subagents.
    pub works: usize,
    pub agents: usize,
    pub mochis: usize,
    pub mochis_wait: bool,
    pub has_mochis: bool,
    pub has_news: bool,
}

impl Tally {
    pub fn of<'a>(view: &View, rows: impl Iterator<Item = &'a Row>) -> Self {
        let mut tally = rows.fold(Self::default(), |mut tally, row| {
            tally.needs += usize::from(row.needs());
            tally.works += usize::from(row.state.is_busy());
            tally.agents += row.crew;
            tally
        });
        for (_, store) in view.machines.stores() {
            let busy = store.mochis.iter().filter(|mochi| mochi.state.is_busy()).count();
            let waits = store.mochis.iter().filter(|mochi| mochi.state == State::Waits).count();
            tally.mochis += busy + waits;
            tally.works += busy;
            tally.needs += waits;
            tally.mochis_wait |= waits > 0;
            tally.has_mochis |= store.facts.known::<Get>().is_some();
        }
        tally.needs += crate::people::waits(view.machines);
        tally.has_news = activity::news::unread(view.store) > 0;
        tally
    }

    /// What it says of what works.
    pub fn at_work(&self, words: &Words) -> Option<String> {
        let what = match (self.has_mochis, self.works) {
            (true, 1) => MOCHI,
            (true, _) => MOCHIS,
            (false, 1) => WORKS,
            (false, _) => WORK,
        };
        let names = [
            (self.works > 0).then(|| words.fill(what, self.works)),
            (self.agents > 0).then(|| words.subagents(self.agents)),
        ];
        let names: Vec<_> = names.into_iter().flatten().collect();
        (!names.is_empty()).then(|| names.join(", "))
    }

    pub fn waits(&self, words: &Words) -> Option<String> {
        (self.needs > 0).then(|| words.fill(if self.needs == 1 { NEEDS } else { NEED }, self.needs))
    }
}

/// Draws them. The count of those that wait goes to the page that lists them, what works tells what was spent today.
pub fn show(ui: &Ui, view: &View, (place, sidebar): (Rect, &mut Sidebar), rows: &[Row], orders: &mut Vec<Order>) {
    let tally = Tally::of(view, rows.iter());
    let pressed = waiting(ui, view, place, tally.needs);
    if pressed.clicked() {
        orders.push(to_activity(view));
    }
    crate::pan::keeps(&pressed);
    if pressed.clicked_by(PointerButton::Middle) {
        orders.extend(activity::clear(rows.iter()));
    }
    let left = crate::people::entry(ui, view, pressed.rect.right_top() + vec2(2.0, 0.0), orders);
    let right = ways(ui, view, place, orders);
    let right = sidebar.pick(ui, view, pos2(right, place.center().y), orders);
    let room = Rect::from_min_max(pos2(left, place.top()), pos2(right, place.bottom()));
    at_work(ui, view, room, &tally, orders);
}

/// How many conversations wait for the person. While none does, a dot says that there is news of Boite.
fn waiting(ui: &Ui, view: &View, place: Rect, needs: usize) -> Response {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let news = activity::news::unread(view.store);
    let told = match (needs, news) {
        (0, 0) => None,
        (0, _) => Some(words.unread(news)),
        _ => Tally { needs, ..Tally::default() }.waits(words),
    };
    let own = (words.say(ACTIVITY), told.as_deref(), Some(words.say(CLEAR)));
    let on = view.shown == Shown::Activity;
    let id = Id::unique(("foot", true));
    let pressed = counted(ui, set, (id, on), place.min + vec2(1.0, 0.0), (icon::INBOX, needs, theme.live), own);
    if needs == 0 && news > 0 {
        let at = pressed.rect.center() + vec2(8.0, -8.0);
        let ground = match on {
            true => theme.active,
            false => {
                let frame = theme.seen(ui.ctx(), Ground::Frame, at);
                frame.lerp_to_gamma(frame.blend(theme.hover), crate::motion::lit(ui.ctx(), pressed.id))
            }
        };
        ui.painter().circle_filled(at, 5.0, ground);
        ui.painter().circle_filled(at, 3.0, theme.accent);
    }
    pressed
}

/// A button of the foot, with its count beside its sign while there is something to count. What it says has its name, what
/// it tells of, and what else it does.
pub fn counted(
    ui: &Ui,
    set: &Setter,
    (id, on): (Id, bool),
    at: Pos2,
    (sign, count, ink): (char, usize, Color32),
    (name, told, does): (&str, Option<&str>, Option<&str>),
) -> Response {
    let theme = set.theme;
    let said = (count > 0).then(|| set.line(few(count), Theme::text(Face::Title, TEXT_META, ink), 60.0));
    let wide = said.as_ref().map_or(TALL, |said| said.size().x + 35.0);
    let button = Rect::from_min_size(at, vec2(wide, TALL));
    if on {
        chosen(ui, theme, button);
    }
    let full = told.map_or_else(|| name.into(), |told| format!("{name}, {told}"));
    let pressed = press(ui, id, button, &full, Look::Bare, theme);
    let center = pos2(button.left() + if count > 0 { 14.5 } else { 16.0 }, button.center().y);
    let muted = if on || pressed.hovered() { theme.foreground } else { theme.muted };
    let mark = set.icon(sign, 17.0, muted);
    ui.painter().galley(center - mark.size() / 2.0, mark, muted);
    if let Some(said) = said {
        ui.painter().galley(pos2(button.left() + 28.0, center.y - said.size().y / 2.0), said, ink);
    }
    let more: Vec<_> = told.into_iter().chain(does).collect();
    let tip = if more.is_empty() { name.into() } else { format!("{name}\n{}", more.join(" · ")) };
    pressed.on_hover_text(tip)
}

pub fn few(count: usize) -> String {
    if count > 99 { "99+".into() } else { count.to_string() }
}

/// How many conversations and mochis, and how many subagents, work. The subagents give way first in a narrow list.
fn at_work(ui: &Ui, view: &View, room: Rect, tally: &Tally, orders: &mut Vec<Order>) {
    let (works, agents) = (tally.works, tally.agents);
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let inks = [theme.accent_text, theme.accent_text.lerp_to_gamma(theme.foreground, 0.4)];
    let count =
        |of: usize, ink| (of > 0).then(|| (set.line(few(of), Theme::text(Face::Title, TEXT_META, ink), 60.0), ink));
    let mut parts = [count(works, inks[0]), count(agents, inks[1])];
    let wide = |parts: &[Option<(Arc<Galley>, Color32)>]| {
        let each = parts.iter().flatten().map(|(said, _)| said.size().x + 18.5);
        each.reduce(|all, one| all + 8.0 + one).map_or(0.0, |all| all + 10.0)
    };
    if wide(&parts) > room.width() && works > 0 {
        parts[1] = None;
    }
    let wide = wide(&parts);
    if wide == 0.0 || wide > room.width() {
        return;
    }
    let Some(name) = tally.at_work(words) else { return };
    let button = Rect::from_min_size(room.min, vec2(wide, TALL));
    let pressed = press(ui, Id::unique("foot work"), button, &name, Look::Bare, theme).on_hover_text(name);
    let mut left = button.left() + 5.0;
    for (nth, part) in parts.into_iter().enumerate() {
        let Some((said, ink)) = part else { continue };
        let sign = pos2(left + 6.5, button.center().y);
        if nth == 0 {
            // It stands still here: the rows are where work turns.
            let points = (0..=36).map(|step| sign + 5.5 * Vec2::angled((f32::from(step as u8) * 7.5).to_radians()));
            ui.painter().line(points.collect(), Stroke::new(2.0, ink));
        } else {
            let mark = set.icon(icon::BOT, 14.0, ink);
            ui.painter().galley(sign - mark.size() / 2.0, mark, ink);
        }
        let wide = said.size().x;
        ui.painter().galley(pos2(left + 18.5, sign.y - said.size().y / 2.0), said, ink);
        left += wide + 26.5;
    }
    today::under(view, &pressed, orders);
}

/// What stands at its right end. Gives where it begins.
fn ways(ui: &Ui, view: &View, place: Rect, orders: &mut Vec<Order>) -> f32 {
    let gear = gear(ui, view, pos2(place.right() - 16.0, place.center().y), orders);
    let left = limits::gauge(ui, view, gear.left_center() - vec2(2.0, 0.0), orders);
    let has_whip = whip::button(ui, view.set, view.store.whip, pos2(left - 18.0, gear.center().y), orders);
    let left = if has_whip { left - 34.0 } else { left };
    let has_news = updates::show(ui, view, pos2(left - 18.0, gear.center().y), true, orders);
    if has_news { left - 36.0 } else { left }
}

/// What stays in the bar while there is no list: the way to the settings, to Activity, and to what is new. Gives where
/// the next one stands.
pub fn above(ui: &Ui, view: &View, at: Pos2, orders: &mut Vec<Order>) -> f32 {
    gear(ui, view, at, orders);
    let place = Rect::from_center_size(at - vec2(TALL + 2.0, 0.0), Vec2::splat(TALL));
    if waiting(ui, view, place.translate(vec2(-1.0, 0.0)), 0).clicked() {
        orders.push(to_activity(view));
    }
    let next = place.center() - vec2(TALL + 2.0, 0.0);
    if updates::show(ui, view, next, false, orders) { next.x - TALL - 2.0 } else { next.x }
}

fn to_activity(view: &View) -> Order {
    if view.shown == Shown::Activity { Order::Back } else { Order::Show(Shown::Activity) }
}

fn gear(ui: &Ui, view: &View, at: Pos2, orders: &mut Vec<Order>) -> Rect {
    let (set, theme) = (view.set, view.set.theme);
    let gear = Rect::from_center_size(at, Vec2::splat(TALL));
    let name = set.words.say(SETTINGS);
    let hint = view.store.chords.hint(name, "settings", set.words.french);
    if matches!(view.shown, Shown::Settings(_)) {
        chosen(ui, theme, gear);
    }
    if press(ui, Id::unique("settings"), gear, name, Look::Bare, theme).on_hover_text(hint).clicked() {
        // They open on this computer, and a person who is there already stays on the machine they chose.
        let order = Order::Setting(Page::Home, None);
        orders.push(if matches!(view.shown, Shown::Settings(_)) { order } else { order.on(HOME) });
    }
    let on = matches!(view.shown, Shown::Settings(_)) || ui.rect_contains_pointer(gear);
    let ink = if on { theme.foreground } else { theme.muted };
    let mark = set.icon(icon::GEAR, 17.0, ink);
    ui.painter().galley(gear.center() - mark.size() / 2.0, mark, ink);
    gear
}

fn chosen(ui: &Ui, theme: &Theme, place: Rect) {
    ui.painter().rect(place, RADIUS_MD, theme.active, Theme::hairline(theme.edge), StrokeKind::Inside);
}
