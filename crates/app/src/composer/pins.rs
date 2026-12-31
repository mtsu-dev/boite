//! The pins of designs that go with a prompt, each a card over its text: what was said, and where. One is shown on its
//! canvas by a press, and taken out by its cross.

use crate::{
    app::{Canvas, Order, View},
    menu,
    sheet::{Look, press},
    texts::Text,
    theme::{Face, RADIUS_MD, TEXT_META, Theme, icon},
    web::points::{self, Points, sign},
};
use api::references::PreviewReference;
use egui::{Galley, Id, Rect, Role, Sense, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use std::sync::Arc;

const REMOVE: Text = Text("Remove pin #{}", "Retirer l'épingle #{}");
const TALL: f32 = 52.0;
const LEAST: f32 = 148.0;
const MOST: f32 = 248.0;
const GAP: f32 = 6.0;
/// Before its words, and after them.
const HEAD: f32 = 43.0;
const TAIL: f32 = 28.0;

struct Card<'a> {
    pin: &'a PreviewReference,
    said: Arc<Galley>,
    about: Arc<Galley>,
    place: Rect,
}

/// Each where it goes, from the corner of the box on.
fn cards<'a>(view: &View, points: &'a Points, width: f32) -> Vec<Card<'a>> {
    let (set, theme) = (view.set, view.set.theme);
    let mut at = pos2(0.0, 0.0);
    let card = |pin: &'a PreviewReference| {
        let most = MOST.min(width);
        let line = |text: &str, face, ink, room: f32| set.line(text, Theme::text(face, TEXT_META, ink), room);
        let said = line(&pin.text, Face::Medium, theme.foreground, most - HEAD - TAIL);
        let about = line(&points::place(pin), Face::Text, theme.muted, most - HEAD - TAIL - sign(pin));
        let wide = said.size().x.max(about.size().x + sign(pin)) + HEAD + TAIL;
        let size = vec2(wide.max(LEAST).min(most), TALL);
        if at.x > 0.0 && at.x + size.x > width {
            at = pos2(0.0, at.y + TALL + GAP);
        }
        let place = Rect::from_min_size(at, size);
        at.x += size.x + GAP;
        Card { pin, said, about, place }
    };
    points.pins().map(card).collect()
}

/// The room they take above the text.
pub(super) fn height(view: &View, points: &Points, width: f32) -> f32 {
    cards(view, points, width).last().map_or(0.0, |last| last.place.bottom() + 10.0)
}

/// Draws them in the lower part of what is over the text.
pub(super) fn show(ui: &Ui, view: &View, points: &Points, area: Rect, orders: &mut Vec<Order>) {
    let (set, theme) = (view.set, view.set.theme);
    let top = area.bottom() - height(view, points, area.width());
    for (nth, Card { pin, said, about, place }) in cards(view, points, area.width()).into_iter().enumerate() {
        let place = place.translate(vec2(area.left(), top));
        let (id, number) = (Id::unique("pin").with(&pin.id), format!("#{}", nth + 1));
        let name = format!("{number} {}, {}", pin.text, points::place(pin));
        let card = if view.store.designs {
            press(ui, id, place, &name, Look::Drawn, theme)
        } else {
            let card = ui.interact(place, id, Sense::hover());
            card.widget_info(|| WidgetInfo::labeled(Role::Label, true, &name));
            card
        };
        let cross = pos2(place.right() - 14.0, place.top() + 14.0);
        let name = set.words.fill(REMOVE, nth + 1);
        let on = view.store.designs && card.hovered() || card.has_focus();
        let (ground, edge) = if on { (theme.accent_soft, theme.accent) } else { (theme.card, theme.border) };
        ui.painter().rect(place, RADIUS_MD, ground, Theme::hairline(ground.blend(edge)), StrokeKind::Inside);
        let badge = Rect::from_min_size(pos2(place.left() + 10.0, place.center().y - 12.0), vec2(24.0, 24.0));
        ui.painter().rect_filled(badge, 12.0, theme.accent_soft);
        let number = set.line(number, Theme::text(Face::Title, TEXT_META - 1.0, theme.accent_text), f32::INFINITY);
        ui.painter().galley(badge.center() - number.size() / 2.0, number, theme.accent_text);
        let left = place.left() + HEAD;
        ui.painter().galley(pos2(left, place.center().y - 1.0 - said.size().y), said, theme.foreground);
        let below = place.center().y + 1.0;
        if sign(pin) > 0.0 {
            let mark = set.icon(icon::PEN_TOOL, 10.0, theme.muted);
            ui.painter().galley(pos2(left, below + (about.size().y - mark.size().y) / 2.0), mark, theme.muted);
        }
        ui.painter().galley(pos2(left + sign(pin), below), about, theme.muted);
        let card = card.on_hover_text(format!("{}: {}", points::frame(pin), pin.text));
        if menu::small(ui, set, id.with("out"), cross, icon::CLOSE, &name).clicked() {
            orders.push(Order::Design(Canvas::Detach(pin.id.clone())));
        } else if card.clicked() {
            orders.extend(pin.design.clone().map(|place| Order::Design(Canvas::Show(place))));
        }
    }
}
