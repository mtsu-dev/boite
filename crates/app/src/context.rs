//! How much of what the model can hold is used: a ring at the end of the row, and its numbers in a card.

mod cache;
mod card;
mod near;
pub mod shape;

use crate::{
    app::{Order, View},
    chip,
    habits::Control,
    menu,
    sheet::{Look, press},
    texts::Text,
    theme::{Face, TEXT_META, Theme, icon},
};
use api::{
    settings::{AutoCompact, CompactionByType},
    threads::{Context, Thread},
};
use cache::Cache;
use egui::{Galley, Id, Pos2, Rect, Shape as Line, Stroke, Ui, Vec2, pos2};
use shape::Seen;
use std::{
    f32::consts::{FRAC_PI_2, TAU},
    ops::RangeInclusive,
    sync::Arc,
};

const ROOM_LEFT: Text = Text("{}% context left", "{} % de contexte restant");
const NAMED: Text = Text("Context: {}% left", "Contexte : {} % restant");
const NO_READING: Text =
    Text("No measurement received from this agent yet.", "Aucune mesure reçue de cet agent pour l'instant.");
const PENDING: Text =
    Text("Compacted. The new size is not measured yet.", "Compacté. La nouvelle taille n'est pas encore mesurée.");

/// Under this many percent, what is left is written beside the ring.
const SHORT: u32 = 30;
const SPENT: u32 = 10;
const RADIUS: f32 = 4.75;
/// How wide the box is beside an open panel.
const BESIDE: RangeInclusive<f32> = 480.0..=680.0;

/// Where the ring ends, how much room it may take there, and how wide the box is.
pub type Place = (Pos2, (f32, f32));

/// Draws the ring so that it ends at a point. Says where it begins.
pub fn show(
    ui: &Ui,
    view: &View,
    thread: &Thread,
    (end, (room, whole)): Place,
    seen: &mut Option<Seen>,
    orders: &mut Vec<Order>,
) -> f32 {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let used = used(view, thread);
    let left = used.map(percent_left);
    let spent = left.is_some_and(|left| left <= SPENT);
    if !is_shown(view, thread) {
        return end.x;
    }
    let ink = if spent { theme.foreground } else { theme.muted };
    let line = |said: String| set.line(said, Theme::text(Face::Text, TEXT_META, ink), f32::INFINITY);
    let few = left.filter(|left| *left <= SHORT);
    let mut said = few.map(|left| line(words.fill(ROOM_LEFT, left)));
    let cache = Cache::of(thread);
    // It is beside the words alone. French words for a cold one leave the model no room beside an open panel.
    let quiet = words.french && BESIDE.contains(&whole);
    let mut short = cache.filter(|_| said.is_some()).map(|cache| {
        cache.wake(ui.ctx());
        line(if quiet && cache.is_cold() { String::new() } else { cache.short(words) })
    });
    let after = |short: &Option<Arc<Galley>>| {
        short.as_ref().map_or(0.0, |short| if short.is_empty() { 22.0 } else { short.size().x + 25.0 })
    };
    let alone = if chip::pad(whole) < 10.0 { 24.0 } else { 30.0 };
    let wide = |said: &Option<Arc<Galley>>| alone + said.as_ref().map_or(0.0, |said| said.size().x + 7.0);
    // It gives up its words before the model does: when the cache ends, then all but the number, then that.
    if wide(&said) + after(&short) > room {
        short = None;
    }
    if wide(&said) > room {
        said = few.map(|left| line(format!("{left}\u{a0}%"))).filter(|said| alone + 7.0 + said.size().x <= room);
    }
    let beside = after(&short);
    let wide = wide(&said) + beside;
    let place = Rect::from_min_max(pos2(end.x - wide, end.y - 13.0), pos2(end.x, end.y + 13.0));
    let name = left.map_or_else(|| words.say(unread(thread)).to_string(), |left| words.fill(NAMED, left));
    let name = cache.map_or_else(|| name.clone(), |cache| format!("{name}, {}", cache.name(words)));
    let button = press(ui, Id::unique("context"), place, &name, Look::Bare, theme);
    let center = pos2(place.left() + alone / 2.0, end.y);
    let faint = if used.is_some() { 0.28 } else { 0.7 };
    ui.painter().circle_stroke(center, RADIUS, Stroke::new(2.0, ink.gamma_multiply(faint)));
    if let Some(used) = used {
        let steps = (used * 48.0).ceil() as usize;
        let turn = |step: usize| (step as f32 / 48.0).min(used) * TAU - FRAC_PI_2;
        let arc = (0..=steps).map(|step| center + RADIUS * Vec2::angled(turn(step))).collect();
        ui.painter().add(Line::line(arc, Stroke::new(2.0, ink)));
    }
    if let Some(said) = said {
        ui.painter().galley(pos2(center.x + 14.0, end.y - said.size().y / 2.0), said, ink);
    }
    if let Some((short, cache)) = short.zip(cache) {
        let from = pos2(place.right() - 8.0 - beside + 9.0, end.y);
        let clock = set.icon(icon::CLOCK, 13.0, cache.ink(theme));
        ui.painter().galley(from - Vec2::new(0.0, clock.size().y / 2.0), clock, theme.muted);
        ui.painter().galley(pos2(from.x + 16.0, end.y - short.size().y / 2.0), short, ink);
    }
    near::follow(ui, &button);
    let open = chip::stays(ui, &button, 14, |ui| card::show(ui, view, thread, cache, seen, orders));
    menu::put_away(ui, view, &button, Control::Context, orders);
    if !open {
        card::closed(ui.ctx());
        button.on_hover_text(name);
    }
    place.left()
}

/// Whether the ring is there: one that was put away comes back when there is next to nothing left.
pub fn is_shown(view: &View, thread: &Thread) -> bool {
    view.store.shows(Control::Context) || used(view, thread).is_some_and(|used| percent_left(used) <= SPENT)
}

/// How much of what it can hold is used, from 0 to 1.
fn used(view: &View, thread: &Thread) -> Option<f32> {
    let read = measured(thread)?;
    let limit = limit(view, thread, read)?;
    Some((read.tokens as f32 / limit as f32).clamp(0.0, 1.0))
}

fn percent_left(used: f32) -> u32 {
    ((1.0 - used) * 100.0).round() as u32
}

/// How full it is, unless a summary took its place that no answer has measured yet.
fn measured(thread: &Thread) -> Option<&Context> {
    thread.context.as_ref().filter(|read| read.pending != Some(true))
}

/// Why there is no number.
fn unread(thread: &Thread) -> Text {
    if thread.context.is_some() && measured(thread).is_none() { PENDING } else { NO_READING }
}

fn window(read: &Context) -> Option<u64> {
    read.window.filter(|window| *window > 0)
}

/// How far it can go: to where the agent makes it short by itself, or to the end of the window.
fn limit(view: &View, thread: &Thread, read: &Context) -> Option<u64> {
    let own = view.store.settings.get("compactionByType").cloned();
    let own: CompactionByType = own.and_then(|own| serde_json::from_value(own).ok()).unwrap_or_default();
    let own = match (thread.parent_thread_id, thread.agent_session_id) {
        (Some(_), _) => own.subagent,
        (None, Some(_)) => own.bot,
        (None, None) => own.agent,
    };
    let of_all = || {
        let rules = view.store.settings.get("autoCompact").cloned()?;
        serde_json::from_value::<Option<AutoCompact>>(rules).ok()?
    };
    let rules = own.map_or_else(of_all, |own| own.auto_compact);
    let ends = rules.and_then(|rules| rules.tokens).map(|tokens| u64::from(tokens.0));
    ends.into_iter().chain(window(read)).min()
}
