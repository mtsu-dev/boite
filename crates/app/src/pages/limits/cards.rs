//! A card for each account: its name, what is left of each of its windows, its credits, and when it was read. The cards
//! of our own accounts go in the order that a person drags them to.

use super::{Hand, alerts, extras};
use crate::{
    app::Order,
    form::Form,
    limits, logo,
    pages::accounts::ordered,
    popover::tag,
    sheet::{Look, press},
    texts::{ACCOUNTS, Text},
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, icon},
    times::local,
};
use api::{
    accounts::{Observation, Quota, QuotaGateway, QuotaStatus, Window},
    gateway::{Display, EntryStatus},
};
use egui::{
    Color32, CursorIcon, Event, EventFilter, Id, Key, Rect, Response, Sense, Shape, StrokeKind, UiBuilder, Vec2, pos2,
    vec2,
};

const REORDER: Text =
    Text("Reorder {}. Drag or use the arrow keys.", "Réordonner {}. Glissez ou utilisez les flèches du clavier.");
const OBSERVED: Text = Text("Observed {}", "Relevé du {}");
const CHECKED: Text = Text("Updated {}", "Mis à jour {}");
const ONE: Text = Text("1 account", "1 compte");
const NO_READING: Text = Text("No quota reading available.", "Aucune lecture de quota disponible.");
const OUTSIDE: Text = Text("{}% used outside Douane", "{}\u{a0}% consommés hors Douane");
const NARROWEST: f32 = 320.0;

/// What an account is called: one that stands for several says how many.
pub fn name(form: &Form, quota: &Quota) -> String {
    let words = form.view.set.words;
    match &quota.gateway {
        Some(QuotaGateway { display: Display::Average, accounts, .. }) => {
            let count = if *accounts == 1 { words.say(ONE).into() } else { words.fill(ACCOUNTS, accounts) };
            format!("{} · {count}", quota.provider_name)
        }
        _ if quota.label.trim().is_empty() => quota.provider_name.clone(),
        _ => words.account(&quota.label).into(),
    }
}

pub fn show(form: &mut Form, hand: &mut Hand, quotas: &[&Quota], moves: bool) {
    let mut wish = None;
    let places = form.cells(quotas.len(), (NARROWEST, 2, true), |form, nth| {
        let handle = card(form, hand, quotas[nth], moves);
        wish = wish.or(handle.and_then(|handle| asked(form, hand, quotas, (nth, &handle))));
    });
    let theme = form.view.set.theme;
    let held = hand.drags.as_ref().and_then(|held| quotas.iter().position(|quota| quota.account_id == *held));
    let Some(from) = held else { return move_to(form, quotas, wish) };
    form.ui.painter().rect_stroke(places[from], RADIUS_LG, Theme::hairline(theme.muted), StrokeKind::Inside);
    let pointer = form.ui.input(|input| input.pointer.latest_pos());
    let over = pointer.and_then(|at| places.iter().position(|place| place.contains(at)));
    if let Some(over) = over.filter(|over| *over != from) {
        form.ui.painter().rect_stroke(places[over], RADIUS_LG, Theme::hairline(theme.accent), StrokeKind::Inside);
    }
    if form.ui.input(|input| input.pointer.any_released()) {
        hand.drags = None;
        wish = over.filter(|over| *over != from).map(|over| (from, over));
    }
    move_to(form, quotas, wish);
}

/// Where the arrow keys take a card, whose handle also begins a drag.
fn asked(form: &Form, hand: &mut Hand, quotas: &[&Quota], (nth, handle): (usize, &Response)) -> Option<(usize, usize)> {
    if handle.drag_started() {
        hand.drags = Some(quotas[nth].account_id.clone());
    }
    if !handle.has_focus() {
        return None;
    }
    let keeps = EventFilter { vertical_arrows: true, ..EventFilter::default() };
    form.ui.memory_mut(|memory| memory.set_focus_lock_filter(handle.id, keeps));
    let last = quotas.len() - 1;
    let to = form.ui.input(|input| {
        let pressed = input.events.iter().find_map(|event| match event {
            Event::Key { key, pressed: true, .. } => Some(*key),
            _ => None,
        });
        match pressed? {
            Key::ArrowUp => nth.checked_sub(1),
            Key::ArrowDown => Some(nth + 1),
            Key::Home => Some(0),
            Key::End => Some(last),
            _ => None,
        }
    });
    to.filter(|to| *to != nth && *to <= last).map(|to| (nth, to))
}

fn move_to(form: &mut Form, quotas: &[&Quota], wish: Option<(usize, usize)>) {
    let Some((from, to)) = wish else { return };
    let mut ids: Vec<_> = quotas.iter().map(|quota| quota.account_id.clone()).collect();
    let moved = ids.remove(from);
    ids.insert(to, moved);
    form.orders.push(Order::Set("quotaOrder", ordered(form.view.store, ids)));
}

fn window(form: &mut Form, window: &Window, leads: bool) {
    let rect = form.more(if leads {
        72.0
    } else if window.resets_at.is_some() {
        62.0
    } else {
        44.0
    });
    let place = Rect::from_min_max(rect.min - vec2(32.0, 0.0), rect.max + vec2(4.0, 0.0));
    let mut ui = form.ui.new_child(UiBuilder::new().max_rect(place).id_salt(&window.id));
    limits::whole(&mut ui, form.view.set, window, leads);
    if let Some(share) = window.outside_percent.filter(|share| *share > 0.0) {
        let words = form.view.set.words;
        form.remark(&words.fill(OUTSIDE, words.share(share)), form.view.set.theme.muted);
    }
}

/// Draws one. Gives the handle that moves it.
fn card(form: &mut Form, hand: &mut Hand, quota: &Quota, moves: bool) -> Option<Response> {
    form.ui.add_space(14.0);
    let handle = head(form, hand, quota, moves);
    alerts::show(form, hand, quota);
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let main = limits::first(quota);
    let windows = &quota.limits.windows;
    if let Some(main) = main {
        window(form, main, true);
    }
    let mut others = windows.iter().filter(|window| main.is_none_or(|main| main.id != window.id)).peekable();
    if others.peek().is_some() {
        form.ui.add_space(2.0);
        let rule = form.more(12.0);
        form.ui.painter().hline(rule.x_range(), rule.top(), Theme::hairline(theme.border));
    }
    others.for_each(|window| self::window(form, window, false));
    extras::credits(form, quota);
    extras::resets(form, hand, quota);
    let pooled = quota.gateway.as_ref().is_some_and(|gateway| !gateway.credits.is_empty());
    let has_reading = !windows.is_empty() || pooled;
    if has_reading && (quota.status == QuotaStatus::Unavailable || quota.error.is_some()) {
        let at = quota.checked_at.map(|at| format!(" · {}", words.moment(at))).unwrap_or_default();
        form.remark(&format!("{}{at}", words.say(limits::STALE)), theme.muted);
    }
    match &quota.error {
        Some(problem) => form.remark(&words.kept(problem), theme.danger),
        None if !has_reading => form.remark(words.say(NO_READING), theme.muted),
        None => {}
    }
    form.ui.add_space(8.0);
    handle
}

fn head(form: &mut Form, hand: &mut Hand, quota: &Quota, moves: bool) -> Option<Response> {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let rect = form.more(54.0);
    let tile = Rect::from_min_size(rect.min, Vec2::splat(38.0));
    let called = name(form, quota);
    form.ui.painter().rect(tile, RADIUS_LG, theme.surface_3, Theme::hairline(theme.border), StrokeKind::Inside);
    let handle = moves.then(|| {
        let id = Id::unique(("reorder", &quota.account_id));
        let says = set.words.fill(REORDER, &called);
        press(form.ui, id, tile, &says, Look::Bare, theme);
        let handle = form.ui.interact(tile, id, Sense::click_and_drag());
        handle.on_hover_text(says).on_hover_cursor(CursorIcon::Grab)
    });
    logo::show(form.ui, set, &quota.provider_id, &quota.provider_name, tile.center(), 22.0);
    let mut right = rect.right();
    if alerts::has(quota) {
        alerts::bell(form, hand, quota, pos2(right - 14.0, tile.center().y));
        right -= 36.0;
    }
    let left = tile.right() + 11.0;
    let title = set.line(called, Theme::text(Face::Title, TEXT_BODY, theme.foreground), right - left);
    let tall = title.size().y;
    let at = pos2(left, tile.center().y - if says_more(quota) { tall + 1.0 } else { tall / 2.0 });
    form.read(at, title, theme.foreground);
    about(form, quota, pos2(left, tile.center().y + 11.0));
    handle
}

fn says_more(quota: &Quota) -> bool {
    let gateway = quota.gateway.as_ref();
    quota.checked_at.is_some() || gateway.is_some_and(|one| one.plan.is_some() || one.status != EntryStatus::Ready)
}

/// Its plan, how its gateway sees it, and when it was read.
fn about(form: &mut Form, quota: &Quota, mut at: egui::Pos2) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    if let Some(gateway) = &quota.gateway {
        if let Some(plan) = &gateway.plan {
            at.x = tag(form.ui, set, at, plan, theme.muted) + 8.0;
        }
        let state: Option<(Text, Color32)> = match gateway.status {
            EntryStatus::Ready => None,
            EntryStatus::Cooldown => Some((Text("Cooling down", "En pause"), theme.foreground)),
            EntryStatus::Error => Some((crate::texts::FAILED, theme.danger)),
            EntryStatus::Disabled => Some((Text("Disabled", "Désactivé"), theme.muted)),
        };
        if let Some((state, ink)) = state {
            let from = at.x;
            at.x = tag(form.ui, set, at, words.say(state), ink) + 8.0;
            if let Some(Some(reason)) = &gateway.status_reason {
                let place = Rect::from_min_max(pos2(from, at.y - 9.0), pos2(at.x - 8.0, at.y + 9.0));
                form.ui.interact(place, form.ui.scope_id().with("state"), Sense::hover()).on_hover_text(reason);
            }
        }
    }
    let Some(read) = quota.checked_at else { return };
    let seen = quota.source == Some(Observation::Observation);
    let time = if seen {
        let then = local(read);
        format!("{} {}", then.format("%d/%m"), words.time(&then))
    } else {
        words.moment(read)
    };
    let clock = set.icon(icon::CLOCK, 11.0, theme.muted);
    let said = set.line(&time, Theme::text(Face::Text, TEXT_META, theme.muted), 200.0);
    let place = Rect::from_min_size(pos2(at.x, at.y - said.size().y / 2.0), said.size() + vec2(16.0, 0.0));
    form.ui.painter().galley(pos2(at.x, at.y - clock.size().y / 2.0), clock, theme.muted);
    form.ui.painter().add(Shape::galley(place.min + vec2(16.0, 0.0), said, theme.muted));
    let whole = words.fill(if seen { OBSERVED } else { CHECKED }, time);
    let read = form.ui.interact(place, form.ui.scope_id().with("read"), Sense::hover());
    read.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &whole));
    read.on_hover_text(&whole);
}
