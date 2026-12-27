//! Which scene a new conversation has: none, one by chance, or one of those shown under it.

use super::{
    Scenery,
    gallery::{SIZE, tiles},
};
use crate::{
    app::Order,
    form::Form,
    pages::table,
    sheet::{Look, press},
    texts::Text,
    theme::{Face, RADIUS_MD, TEXT_META, Theme},
};
use egui::{Color32, Rect, Role, Shape, Stroke, StrokeKind, WidgetInfo, epaint::RectShape, pos2, vec2};
use serde::Deserialize;

const KEY: &str = "window.look.backdrop";
const OFF: Text = Text("Off", "Aucun");
const RANDOM: Text = Text("Random", "Au hasard");
const GAP: f32 = 8.0;
/// Below this width there are three in a row.
const NARROW: f32 = 640.0;
/// What names one, under it.
const NAME: f32 = 26.0;

pub fn show(form: &mut Form, name: &str) {
    let words = form.view.set.words;
    let now = Scenery::deserialize(table::value(&form.view, KEY)).unwrap_or_default();
    let all = [(Scenery::Off, words.say(OFF).to_string()), (Scenery::Random, words.say(RANDOM).to_string())];
    let first = form.pick(name, "", &all, now);
    let chosen = first.or(scenes(form, now));
    form.orders.extend(chosen.map(|to| Order::Set(KEY, serde_json::to_value(to).unwrap_or_default())));
}

fn scenes(form: &mut Form, now: Scenery) -> Option<Scenery> {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let columns = if form.wide() < NARROW { 3 } else { 6 };
    let wide = ((form.wide() - GAP * (columns - 1) as f32) / columns as f32).floor();
    let tall = (wide * f32::from(SIZE[1]) / f32::from(SIZE[0])).round();
    let rows = Scenery::ALL.len().div_ceil(columns);
    let room = form.more(rows as f32 * (tall + NAME + GAP) + 6.0);
    // Out of view they have their name and their place, for the keyboard. They are drawn once they are seen.
    let is_seen = form.ui.is_rect_visible(room);
    let (there, mut chosen) = (if is_seen { tiles(form.ui.ctx(), theme) } else { Vec::new() }, None);
    for (nth, scene) in Scenery::ALL.into_iter().enumerate() {
        let at = vec2((nth % columns) as f32 * (wide + GAP), (nth / columns) as f32 * (tall + NAME + GAP));
        let place = Rect::from_min_size(room.min + at, vec2(wide, tall));
        let (name, on) = (set.words.say(scene.name()), scene == now);
        let whole = place.with_max_y(place.bottom() + NAME);
        let pressed = press(form.ui, form.ui.scope_id().with(("scene", name)), whole, name, Look::Bare, theme);
        pressed.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, name));
        let painter = form.ui.painter();
        let ground = there.get(nth).map_or_else(
            || RectShape::filled(place, RADIUS_MD, theme.background),
            |tile| {
                let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                RectShape::filled(place, RADIUS_MD, Color32::WHITE).with_texture(tile.id(), all)
            },
        );
        painter.add(Shape::Rect(ground));
        let (edge, kind) = match (on, pressed.hovered()) {
            (true, _) => (Stroke::new(2.0, theme.accent), StrokeKind::Outside),
            (false, true) => (Theme::hairline(theme.subtle), StrokeKind::Inside),
            (false, false) => (Theme::hairline(theme.border), StrokeKind::Inside),
        };
        painter.rect_stroke(place.expand(if on { 1.0 } else { 0.0 }), RADIUS_MD, edge, kind);
        let ink = if on || pressed.hovered() { theme.foreground } else { theme.subtle };
        let said = set.line(name, Theme::text(Face::Text, TEXT_META, ink), wide);
        let middle = pos2(place.center().x, place.bottom() + NAME / 2.0 + 2.0);
        painter.galley(middle - said.size() / 2.0, said, ink);
        chosen = chosen.or((pressed.clicked() && !on).then_some(scene));
    }
    chosen
}
