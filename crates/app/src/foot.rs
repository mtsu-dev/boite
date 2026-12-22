//! The foot of the list: how many conversations wait for the person and how many are at work, whatever is folded above.

use crate::{
    app::{Order, View},
    card::ring,
    order::Card,
    search::Sought,
    sheet::{Look, press},
    theme::{Face, TEXT_BODY, Theme, icon},
};
use egui::{Id, Rect, Ui, pos2, vec2};

pub const TALL: f32 = 32.0;

/// Draws them. Each goes to where they are listed by their names.
pub fn show<'a>(ui: &Ui, view: &View, place: Rect, cards: impl Iterator<Item = &'a Card>, orders: &mut Vec<Order>) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let (needs, works) = cards.flat_map(|card| &card.rows).fold((0, 0), |(needs, works), row| {
        (needs + usize::from(row.state.needs()), works + usize::from(row.state.is_busy()))
    });
    let mut left = place.left() + 1.0;
    for (count, name, ink, waits) in
        [(needs, words.needs_you, theme.live, true), (works, words.working_word, theme.accent_text, false)]
    {
        if count == 0 {
            continue;
        }
        let said = set.line(count.to_string(), Theme::text(Face::Title, TEXT_BODY, ink), f32::INFINITY);
        let button = Rect::from_min_size(pos2(left, place.top()), vec2(28.0 + said.size().x + 8.0, TALL));
        let name = format!("{name}: {count}");
        if press(ui, Id::unique(("foot", waits)), button, &name, Look::Bare, theme).on_hover_text(name).clicked() {
            orders.push(Order::Seek(Sought::Conversation));
        }
        let sign = pos2(button.left() + 14.0, button.center().y);
        if waits {
            let mark = set.icon(icon::INBOX, 16.0, theme.muted);
            ui.painter().galley(sign - mark.size() / 2.0, mark, theme.muted);
        } else {
            ring(ui, theme, sign);
        }
        ui.painter().galley(pos2(button.left() + 28.0, sign.y - said.size().y / 2.0), said, ink);
        left = button.right() + 2.0;
    }
}
