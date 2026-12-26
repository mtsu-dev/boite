//! The foot of the list: how many conversations wait for the person and how many are at work, whatever is folded above,
//! then what is newer, what is left of the subscriptions, and the settings.

mod today;

use crate::{
    activity,
    app::{Order, Shown, View},
    card::ring,
    limits,
    order::Card,
    pages::Page,
    sheet::{Look, press},
    texts::{ACTIVITY, NEEDS_YOU, SETTINGS, Text, WORKING_WORD},
    theme::{Face, RADIUS_MD, TEXT_META, Theme, icon},
    updates,
};
use egui::{Id, PointerButton, Rect, Response, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

pub const TALL: f32 = 32.0;
const CREW: Text = Text("Subagents at work: {}", "Sous-agents au travail : {}");

const CLEAR: Text =
    Text("Middle-click to clear the news of what ended", "Clic molette pour effacer les nouvelles de ce qui a fini");

/// Draws them. The count of those that wait goes to the page that lists them, what works tells what was spent today.
pub fn show<'a>(ui: &Ui, view: &View, place: Rect, cards: impl Iterator<Item = &'a Card>, orders: &mut Vec<Order>) {
    let rows: Vec<_> = cards.flat_map(|card| &card.rows).collect();
    let (needs, works, agents) = rows.iter().fold((0, 0, 0), |(needs, works, agents), row| {
        let of = |is| usize::from(is);
        (needs + of(row.needs()), works + of(row.state.is_busy()), agents + row.crew + row.asking)
    });
    let works = works + view.store.mochis.iter().filter(|mochi| mochi.state.is_busy()).count();
    let pressed = waiting(ui, view, place, needs);
    if pressed.clicked() {
        orders.push(if view.shown == Shown::Activity { Order::Back } else { Order::Show(Shown::Activity) });
    }
    if pressed.clicked_by(PointerButton::Middle) {
        orders.extend(activity::clear(rows.into_iter()));
    }
    let right = ways(ui, view, place, orders);
    let room = Rect::from_min_max(pos2(pressed.rect.right() + 2.0, place.top()), pos2(right, place.bottom()));
    at_work(ui, view, room, (works, agents), orders);
}

/// How many conversations wait for the person. While none does, a dot says that there is news of Boite.
fn waiting(ui: &Ui, view: &View, place: Rect, needs: usize) -> Response {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let said = (needs > 0).then(|| set.line(needs.to_string(), Theme::text(Face::Title, TEXT_META, theme.live), 60.0));
    let wide = said.as_ref().map_or(TALL, |said| said.size().x + 35.0);
    let button = Rect::from_min_size(place.min + vec2(1.0, 0.0), vec2(wide, TALL));
    let news = activity::news::unread(view.store);
    let name = match (needs, news) {
        (0, 0) => words.say(ACTIVITY).into(),
        (0, _) => format!("{}, {}", words.say(ACTIVITY), words.unread(news)),
        _ => format!("{}, {}: {needs}", words.say(ACTIVITY), words.say(NEEDS_YOU)),
    };
    if view.shown == Shown::Activity {
        chosen(ui, theme, button);
    }
    let pressed = press(ui, Id::unique(("foot", true)), button, &name, Look::Bare, theme);
    let center = pos2(button.left() + if needs > 0 { 14.0 } else { 16.0 }, button.center().y);
    let mark = set.icon(icon::INBOX, 17.0, theme.muted);
    ui.painter().galley(center - mark.size() / 2.0, mark, theme.muted);
    if let Some(said) = said {
        ui.painter().galley(pos2(button.left() + 28.0, center.y - said.size().y / 2.0), said, theme.live);
    } else if news > 0 {
        ui.painter().circle(center + vec2(8.0, -8.0), 3.0, theme.accent, Stroke::new(2.0, theme.frame));
    }
    pressed.on_hover_text(format!("{name}\n{}", words.say(CLEAR)))
}

/// How many conversations and mochis, and how many subagents, work, as long as there is room for them.
fn at_work(ui: &Ui, view: &View, room: Rect, (works, agents): (usize, usize), orders: &mut Vec<Order>) {
    let (set, ink, words) = (view.set, view.set.theme.accent_text, view.set.words);
    let count = |count: usize| set.line(count.to_string(), Theme::text(Face::Title, TEXT_META, ink), 60.0);
    let counts = [works, agents].map(|of| (of > 0).then(|| count(of)));
    let wide: f32 = counts.iter().flatten().map(|said| said.size().x + 35.0).sum();
    if wide == 0.0 || wide > room.width() {
        return;
    }
    let button = Rect::from_min_size(room.min, vec2(wide, TALL));
    let names = [
        (works > 0).then(|| format!("{}: {works}", words.say(WORKING_WORD))),
        (agents > 0).then(|| words.fill(CREW, agents)),
    ];
    let name = names.into_iter().flatten().collect::<Vec<_>>().join(", ");
    let pressed = press(ui, Id::unique("foot work"), button, &name, Look::Bare, set.theme).on_hover_text(name);
    let mut left = button.left();
    for (nth, said) in counts.into_iter().enumerate() {
        let Some(said) = said else { continue };
        let sign = pos2(left + 14.0, button.center().y);
        if nth == 0 {
            ring(ui, set.theme, sign);
        } else {
            let mark = set.icon(icon::BOT, 16.0, set.theme.muted);
            ui.painter().galley(sign - mark.size() / 2.0, mark, set.theme.muted);
        }
        let wide = said.size().x + 35.0;
        ui.painter().galley(pos2(left + 28.0, sign.y - said.size().y / 2.0), said, ink);
        left += wide;
    }
    today::under(view, &pressed, orders);
}

/// What stands at its right end. Gives where it begins.
fn ways(ui: &Ui, view: &View, place: Rect, orders: &mut Vec<Order>) -> f32 {
    let (set, theme) = (view.set, view.set.theme);
    let gear = Rect::from_center_size(pos2(place.right() - 16.0, place.center().y), Vec2::splat(TALL));
    let name = set.words.say(SETTINGS);
    if matches!(view.shown, Shown::Settings(_)) {
        chosen(ui, theme, gear);
    }
    if press(ui, Id::unique("settings"), gear, name, Look::Bare, theme).on_hover_text(name).clicked() {
        orders.push(Order::Show(Shown::Settings(Page::Home)));
    }
    let mark = set.icon(icon::GEAR, 17.0, theme.muted);
    ui.painter().galley(gear.center() - mark.size() / 2.0, mark, theme.muted);
    let left = limits::gauge(ui, view, gear.left_center() - vec2(2.0, 0.0), orders);
    let has_news = updates::show(ui, view, pos2(left - 18.0, gear.center().y), orders);
    if has_news { left - 36.0 } else { left }
}

fn chosen(ui: &Ui, theme: &Theme, place: Rect) {
    ui.painter().rect(place, RADIUS_MD, theme.active, Theme::hairline(theme.edge), StrokeKind::Inside);
}
