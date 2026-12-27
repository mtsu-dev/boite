//! The pins of designs that went with a prompt, in its bubble: each says what the person said of a place, and leads there.

use super::Scene;
use crate::{
    app::{Canvas, Order},
    sheet::{Look, Sheet, extent},
    store::Message,
    texts::Text,
    theme::{Face, RADIUS_MD, TEXT_META, Theme, icon},
    web::points::{self, Points, sign},
};
use api::references::PreviewReference;
use egui::{Align2, Rect, pos2, vec2};

const SHOW: Text = Text("Show on canvas", "Voir sur le canvas");
const WIDEST: f32 = 380.0;
/// Before its words, and after them.
const HEAD: f32 = 38.0;
const TAIL: f32 = 28.0;

/// What a message points at, for the agent that its turn ran on.
pub fn read(scene: &Scene, message: &Message, all: Vec<PreviewReference>) -> Points {
    let turn = scene.open.turns.iter().find(|turn| turn.id == message.head.turn_id);
    let ran = turn.map(|turn| (&*turn.execution.provider_id, turn.execution.model.as_deref()));
    let own = || scene.store.thread(scene.open.thread).map(|own| (&*own.provider_id, own.model.as_deref()));
    let (agent, model) = ran.or_else(own).unwrap_or_default();
    Points::of(all).read_by(scene.store, agent, model)
}

/// All of them, one under another.
pub fn chips(scene: &Scene, pins: &[&PreviewReference], width: f32) -> Sheet {
    let mut sheet = Sheet::default();
    for (nth, pin) in pins.iter().enumerate() {
        let top = if nth == 0 { 0.0 } else { sheet.size.y + 6.0 };
        sheet.place(&chip(scene, nth + 1, pin, width.min(WIDEST)), vec2(0.0, top));
    }
    sheet
}

fn chip(scene: &Scene, number: usize, pin: &PreviewReference, most: f32) -> Sheet {
    let (set, theme) = (scene.set, scene.set.theme);
    let place = pin.design.clone().filter(|_| scene.store.designs);
    let tail = if place.is_some() { TAIL } else { 10.0 };
    let room = most - HEAD - tail;
    let said = set.text(pin.text.to_string(), Theme::text(Face::Text, 13.0, theme.foreground), room);
    let about = set.line(points::place(pin), Theme::text(Face::Text, TEXT_META - 1.0, theme.muted), room - sign(pin));
    let words = extent(&said, room);
    let wide = words.x.max(about.size().x + sign(pin)) + HEAD + tail;
    let whole = Rect::from_min_size(pos2(0.0, 0.0), vec2(wide, words.y + about.size().y + 18.0));
    let mut sheet = Sheet::default();
    sheet.fill(whole, RADIUS_MD, theme.card, theme.accent_edge);
    let badge = Rect::from_min_size(pos2(8.0, 8.0), vec2(22.0, 22.0));
    let name = format!("#{number} {}", pin.text);
    if let Some(place) = place {
        sheet.press(whole, name, Look::Drawn, Order::Design(Canvas::Show(place)));
        sheet.hint(set.words.say(SHOW));
        let go = set.icon(icon::UP_RIGHT, 13.0, theme.muted);
        sheet.mark(Align2::CENTER_CENTER, pos2(wide - 16.0, whole.center().y), go);
    } else {
        sheet.told(whole, name, false);
    }
    sheet.fill(badge, 11, theme.accent_soft, theme.accent_soft);
    let digits = Theme::text(Face::Title, TEXT_META - 1.0, theme.accent_text);
    sheet.mark(Align2::CENTER_CENTER, badge.center(), set.line(format!("#{number}"), digits, f32::INFINITY));
    let below = 8.0 + words.y + 2.0;
    if sign(pin) > 0.0 {
        let mark = set.icon(icon::PEN_TOOL, 10.0, theme.muted);
        sheet.mark(Align2::LEFT_CENTER, pos2(HEAD, below + about.size().y / 2.0), mark);
    }
    sheet.text(pos2(HEAD, 8.0), said);
    sheet.mark(Align2::LEFT_TOP, pos2(HEAD + sign(pin), below), about);
    sheet
}

/// What a copy of the prompt says of them.
pub fn copied(words: &str, pins: &[&PreviewReference]) -> String {
    let line = |(nth, pin): (usize, &&PreviewReference)| format!("#{} {}: {}", nth + 1, points::frame(pin), pin.text);
    let lines = pins.iter().enumerate().map(line).collect::<Vec<_>>().join("\n");
    [words, &lines].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n\n")
}
