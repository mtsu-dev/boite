//! How much of what the model can hold is used: a ring at the end of the row, and its numbers in a card.

use crate::{
    app::{Order, View},
    chip, menu,
    sheet::{Look, press},
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::threads::{Thread, ThreadStatus};
use egui::{Id, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};
use std::f32::consts::{FRAC_PI_2, TAU};

/// Under this many percent, what is left is written beside the ring.
const SHORT: u32 = 30;
const SPENT: u32 = 10;
const RADIUS: f32 = 5.25;
const WIDE: f32 = 250.0;

/// Draws the ring so that it ends at a point, with its words when they begin after `from`. Says where it begins.
pub fn show(ui: &Ui, view: &View, thread: &Thread, (end, top, from): (Pos2, f32, f32), orders: &mut Vec<Order>) -> f32 {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let read = thread.context.as_ref().and_then(|read| Some((read.tokens, read.window.filter(|window| *window > 0)?)));
    let used = read.map(|(tokens, window)| (tokens as f32 / window as f32).clamp(0.0, 1.0));
    let left = used.map(|used| ((1.0 - used) * 100.0).round() as u32);
    let ink = if left.is_some_and(|left| left <= SPENT) { theme.live } else { theme.muted };
    let said = left
        .filter(|left| *left <= SHORT)
        .map(|left| set.line(words.room_left(left), Theme::text(Face::Text, TEXT_META, ink), f32::INFINITY))
        .filter(|said| end.x - said.size().x - 35.0 > from);
    let wide = 30.0 + said.as_ref().map_or(0.0, |said| said.size().x + 5.0);
    let place = Rect::from_min_max(pos2(end.x - wide, end.y - 14.0), pos2(end.x, end.y + 14.0));
    let name = left.map_or_else(|| words.no_reading.to_string(), |left| words.room_left(left));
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
    let open = chip::card(ui, &button, top, 6, |ui| {
        ui.set_width(WIDE);
        let line = |ui: &mut Ui, said: &str, face, size, ink| {
            let said = set.text(said, Theme::text(face, size, ink), WIDE - 20.0);
            let place = ui.allocate_response(vec2(WIDE, said.size().y + 6.0), Sense::hover()).rect;
            ui.painter().galley(place.min + vec2(10.0, 3.0), said, ink);
        };
        line(ui, words.context, Face::Title, TEXT_BODY, theme.foreground);
        match read {
            Some((tokens, window)) => line(ui, &words.tokens_of(tokens, window), Face::Text, TEXT_META, theme.muted),
            None => line(ui, words.no_reading, Face::Text, TEXT_META, theme.subtle),
        }
        let works = matches!(thread.status, ThreadStatus::Running | ThreadStatus::Queued | ThreadStatus::Waiting);
        if works {
            line(ui, words.compact_after, Face::Text, TEXT_META, theme.subtle);
        } else if menu::item(ui, set, icon::SHRINK, words.compact) {
            orders.push(Order::Compact(thread.id));
        }
    });
    if !open {
        button.on_hover_text(name);
    }
    place.left()
}
