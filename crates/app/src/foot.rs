//! The foot of the list: how many conversations wait for the person and how many are at work, whatever is folded above,
//! then what is newer, what is left of the subscriptions, and the settings.

use crate::{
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
use egui::{Id, Pos2, Rect, StrokeKind, Ui, Vec2, pos2, vec2};

pub const TALL: f32 = 32.0;
const CREW: Text = Text("Subagents at work: {}", "Sous-agents au travail : {}");

/// Draws them. The counts go to the page that says what they count.
pub fn show<'a>(ui: &Ui, view: &View, place: Rect, cards: impl Iterator<Item = &'a Card>, orders: &mut Vec<Order>) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let (needs, works, agents) = cards.flat_map(|card| &card.rows).fold((0, 0, 0), |(needs, works, agents), row| {
        let of = |is| usize::from(is);
        (needs + of(row.state.needs()), works + of(row.state.is_busy()), agents + row.crew + row.asking)
    });
    let here = view.shown == Shown::Activity;
    let mut left = place.left() + 1.0;
    for (count, name, ink, waits) in
        [(needs, words.say(NEEDS_YOU), theme.live, true), (works, words.say(WORKING_WORD), theme.accent_text, false)]
    {
        if count == 0 && !waits {
            continue;
        }
        let said = (count > 0).then(|| set.line(count.to_string(), Theme::text(Face::Title, TEXT_META, ink), 60.0));
        let wide = said.as_ref().map_or(TALL, |said| said.size().x + 35.0);
        let button = Rect::from_min_size(pos2(left, place.top()), vec2(wide, TALL));
        let name = match (waits, count) {
            (true, 0) => words.say(ACTIVITY).into(),
            (true, _) => format!("{}, {name}: {count}", words.say(ACTIVITY)),
            (false, _) => format!("{name}: {count}"),
        };
        if waits && here {
            chosen(ui, theme, button);
        }
        if press(ui, Id::unique(("foot", waits)), button, &name, Look::Bare, theme).on_hover_text(name).clicked() {
            orders.push(if here { Order::Back } else { Order::Show(Shown::Activity) });
        }
        let sign = pos2(button.left() + if count > 0 { 14.0 } else { 16.0 }, button.center().y);
        if waits {
            let mark = set.icon(icon::INBOX, 17.0, theme.muted);
            ui.painter().galley(sign - mark.size() / 2.0, mark, theme.muted);
        } else {
            ring(ui, theme, sign);
        }
        if let Some(said) = said {
            ui.painter().galley(pos2(button.left() + 28.0, sign.y - said.size().y / 2.0), said, ink);
        }
        left = button.right() + 2.0;
    }
    crew(ui, view, pos2(left, place.top()), agents, orders);
    ways(ui, view, place, orders);
}

/// How many subagents work for them.
fn crew(ui: &Ui, view: &View, at: Pos2, count: usize, orders: &mut Vec<Order>) {
    let (set, ink) = (view.set, view.set.theme.accent_text);
    if count == 0 {
        return;
    }
    let said = set.line(count.to_string(), Theme::text(Face::Title, TEXT_META, ink), 60.0);
    let button = Rect::from_min_size(at, vec2(said.size().x + 35.0, TALL));
    let name = set.words.fill(CREW, count);
    if press(ui, Id::unique("foot crew"), button, &name, Look::Bare, set.theme).on_hover_text(name).clicked() {
        orders.push(Order::Show(Shown::Activity));
    }
    let mark = set.icon(icon::BOT, 16.0, set.theme.muted);
    ui.painter().galley(pos2(button.left() + 14.0, button.center().y) - mark.size() / 2.0, mark, ink);
    ui.painter().galley(pos2(button.left() + 28.0, button.center().y - said.size().y / 2.0), said, ink);
}

/// What stands at its right end.
fn ways(ui: &Ui, view: &View, place: Rect, orders: &mut Vec<Order>) {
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
    updates::show(ui, view, pos2(left - 18.0, gear.center().y), orders);
}

fn chosen(ui: &Ui, theme: &Theme, place: Rect) {
    ui.painter().rect(place, RADIUS_MD, theme.active, Theme::hairline(theme.edge), StrokeKind::Inside);
}
