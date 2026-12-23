//! How much of what the model can hold is used: a ring at the end of the row, and its numbers in a card.

use crate::{
    app::{Order, View},
    chip,
    sheet::{Look, Setter, press},
    texts::Text,
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::threads::{Compact, CompactParams, Context, Stats, Thread, ThreadParams, ThreadStatus};
use egui::{Color32, Id, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};
use std::f32::consts::{FRAC_PI_2, TAU};

const ROOM_LEFT: Text = Text("{}% context left", "{} % de contexte restant");
const CONTEXT: Text = Text("Context", "Contexte");
const NO_READING: Text =
    Text("No measurement received from this agent yet.", "Aucune mesure reçue de cet agent pour l'instant.");
const COMPACT: Text = Text("Compact context", "Compacter le contexte");
const COMPACT_AFTER: Text = Text("Wait for the current turn to finish", "Attendez la fin du tour en cours");

/// Under this many percent, what is left is written beside the ring.
const SHORT: u32 = 30;
const SPENT: u32 = 10;
const RADIUS: f32 = 5.25;
const WIDE: f32 = 238.0;

/// Draws the ring so that it ends at a point. Says where it begins. A `snug` box has no room for the words.
pub fn show(
    ui: &Ui,
    view: &View,
    thread: &Thread,
    (end, top, snug): (Pos2, f32, bool),
    orders: &mut Vec<Order>,
) -> f32 {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let read = measured(thread).and_then(|read| Some((read.tokens, read.window.filter(|window| *window > 0)?)));
    let used = read.map(|(tokens, window)| (tokens as f32 / window as f32).clamp(0.0, 1.0));
    let left = used.map(|used| ((1.0 - used) * 100.0).round() as u32);
    let ink = if left.is_some_and(|left| left <= SPENT) { theme.foreground } else { theme.muted };
    let said = left
        .filter(|left| *left <= SHORT)
        .map(|left| if snug { format!("{left}\u{a0}%") } else { words.fill(ROOM_LEFT, left) })
        .map(|said| set.line(said, Theme::text(Face::Text, TEXT_META, ink), f32::INFINITY));
    let wide = 30.0 + said.as_ref().map_or(0.0, |said| said.size().x + 5.0);
    let place = Rect::from_min_max(pos2(end.x - wide, end.y - 14.0), pos2(end.x, end.y + 14.0));
    let name = left.map_or_else(|| words.say(unread(thread)).to_string(), |left| words.fill(ROOM_LEFT, left));
    let button = press(ui, Id::unique("context"), place, &name, Look::Bare, theme);
    let center = pos2(place.left() + 15.0, end.y);
    let faint = if used.is_some() { 0.28 } else { 0.7 };
    ui.painter().circle_stroke(center, RADIUS, Stroke::new(2.0, ink.gamma_multiply(faint)));
    if let Some(used) = used {
        let steps = (used * 48.0).ceil() as usize;
        let turn = |step: usize| (step as f32 / 48.0).min(used) * TAU - FRAC_PI_2;
        let arc = (0..=steps).map(|step| center + RADIUS * Vec2::angled(turn(step))).collect();
        ui.painter().add(Shape::line(arc, Stroke::new(2.0, ink)));
    }
    if let Some(said) = said {
        ui.painter().galley(pos2(center.x + 13.0, end.y - said.size().y / 2.0), said, ink);
    }
    if button.clicked() {
        orders.push(Order::learn::<Stats>(ThreadParams { thread_id: thread.id }));
    }
    let open = chip::card(ui, &button, top, 14, |ui| card(ui, view, thread, orders));
    if !open {
        button.on_hover_text(name);
    }
    place.left()
}

/// How full it is, unless a summary took its place that no answer has measured yet.
fn measured(thread: &Thread) -> Option<&Context> {
    thread.context.as_ref().filter(|read| read.pending != Some(true))
}

/// Why there is no number.
fn unread(thread: &Thread) -> Text {
    if thread.context.is_some() && measured(thread).is_none() { PENDING } else { NO_READING }
}

/// What the ring says in numbers, how much was said, and the way to make room.
fn card(ui: &mut Ui, view: &View, thread: &Thread, orders: &mut Vec<Order>) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    ui.set_width(WIDE);
    ui.spacing_mut().item_spacing.y = 0.0;
    let count = |number: u64| words.grouped(number);
    let read = measured(thread);
    let window = read.and_then(|read| read.window).filter(|window| *window > 0);
    let used = read.zip(window).map(|(read, window)| read.tokens as f32 / window as f32);
    let percent = used.map(|used| words.fill(USED, (used * 100.0).round())).unwrap_or_default();
    pair(ui, set, (words.say(CONTEXT), Face::Title, TEXT_BODY, theme.foreground), &percent);
    ui.add_space(8.0);
    match read {
        Some(read) => {
            let of = window.map(|window| format!(" / {}", count(window))).unwrap_or_default();
            line(ui, set, &format!("{}{of} {}", count(read.tokens), words.say(TOKENS)), theme.foreground);
        }
        None => line(ui, set, words.say(unread(thread)), theme.muted),
    }
    if let Some((read, window)) = read.zip(window) {
        ui.add_space(8.0);
        let bar = ui.allocate_response(vec2(WIDE, 6.0), Sense::hover()).rect;
        ui.painter().rect_filled(bar, 3, theme.active);
        let full = bar.width() * used.unwrap_or_default().min(1.0);
        ui.painter().rect_filled(bar.with_max_x(bar.left() + full), 3, theme.muted);
        ui.add_space(8.0);
        let left = if read.tokens > window { OVER } else { FREE };
        line(ui, set, &words.fill(left, count(read.tokens.abs_diff(window))), theme.muted);
    }
    if let Some(stats) = view.store.facts.known::<Stats>().filter(|stats| stats.thread_id == thread.id) {
        rule(ui, set);
        for (name, number) in [(COMPACTIONS, stats.compactions), (PROMPTS, stats.prompts)] {
            pair(ui, set, (words.say(name), Face::Text, TEXT_META, theme.muted), &count(number.into()));
            ui.add_space(6.0);
        }
    }
    ui.add_space(10.0);
    let works = matches!(thread.status, ThreadStatus::Running | ThreadStatus::Queued | ThreadStatus::Waiting);
    let hint = if works { words.say(COMPACT_AFTER) } else { words.say(HINT) };
    ui.add_enabled_ui(!works, |ui| {
        let place = ui.allocate_response(vec2(WIDE, 32.0), Sense::hover()).rect;
        let pressed = press(ui, Id::unique("compact"), place, words.say(COMPACT), Look::Outline, theme);
        let ink = if works { theme.faint } else { theme.foreground };
        let name = set.line(words.say(COMPACT), Theme::text(Face::Text, TEXT_META, ink), WIDE);
        let mark = set.icon(icon::SHRINK, 14.0, ink);
        let left = place.center().x - (name.size().x + 22.0) / 2.0;
        ui.painter().galley(pos2(left, place.center().y - mark.size().y / 2.0), mark, ink);
        ui.painter().galley(pos2(left + 22.0, place.center().y - name.size().y / 2.0), name, ink);
        if pressed.clicked() {
            orders
                .push(Order::tell::<Compact>(CompactParams { thread_id: thread.id, expected_selection_version: None }));
            ui.close();
        }
    });
    ui.add_space(8.0);
    line(ui, set, hint, theme.muted);
}

const USED: Text = Text("{}% used", "{}\u{a0}% utilisé");
const TOKENS: Text = Text("tokens", "jetons");
const FREE: Text = Text("{} tokens available", "{} jetons disponibles");
const OVER: Text = Text("{} tokens over the limit", "{} jetons au-delà de la limite");
const COMPACTIONS: Text = Text("Compactions", "Compactions");
const PROMPTS: Text = Text("Messages sent", "Messages envoyés");
const PENDING: Text =
    Text("Compacted. The new size is not measured yet.", "Compacté. La nouvelle taille n'est pas encore mesurée.");
const HINT: Text = Text(
    "The agent replaces the conversation so far with a summary, which frees context. Every message stays readable here.",
    "L'agent remplace la conversation jusqu'ici par un résumé, ce qui libère du contexte. Chaque message reste lisible ici.",
);

fn line(ui: &mut Ui, set: &Setter, said: &str, ink: Color32) {
    let said = set.text(said, Theme::text(Face::Text, TEXT_META, ink), WIDE);
    let place = ui.allocate_response(vec2(WIDE, said.size().y), Sense::hover()).rect;
    ui.painter().galley(place.min, said, ink);
}

/// A name, and what it comes to at the other end of the line.
fn pair(ui: &mut Ui, set: &Setter, (name, face, size, ink): (&str, Face, f32, Color32), end: &str) {
    let name = set.line(name, Theme::text(face, size, ink), WIDE);
    let end = set.line(end, Theme::text(Face::Text, TEXT_META, set.theme.foreground), WIDE);
    let place = ui.allocate_response(vec2(WIDE, name.size().y), Sense::hover()).rect;
    ui.painter().galley(place.min, name, ink);
    ui.painter().galley(place.right_center() - vec2(end.size().x, end.size().y / 2.0), end, set.theme.foreground);
}

fn rule(ui: &mut Ui, set: &Setter) {
    let place = ui.allocate_response(vec2(WIDE, 25.0), Sense::hover()).rect;
    ui.painter().hline(place.x_range(), place.center().y, Theme::hairline(set.theme.border));
}
