//! The order of the accounts, which a person changes by dragging one over another, or with the arrow keys on it.

use crate::{
    app::Order,
    pages::accounts::ordered,
    store::Store,
    texts::Text,
    theme::{RADIUS_LG, Theme},
};
use api::accounts::Quota;
use egui::{Event, EventFilter, Id, Key, Rect, Response, StrokeKind, Ui};

pub const REORDER: Text =
    Text("Reorder {}. Drag or use the arrow keys.", "Réordonner {}. Glissez ou utilisez les flèches du clavier.");

/// The account that is held, from one frame to the next.
fn held() -> Id {
    Id::unique("the account that is dragged")
}

/// Where the arrow keys take the one of `nth` among so many, whose handle this is.
pub fn asked(ui: &Ui, handle: &Response, nth: usize, many: usize) -> Option<usize> {
    if !handle.has_focus() {
        return None;
    }
    let keeps = EventFilter { vertical_arrows: true, ..EventFilter::default() };
    ui.memory_mut(|memory| memory.set_focus_lock_filter(handle.id, keeps));
    let to = ui.input(|input| {
        let pressed = input.events.iter().find_map(|event| match event {
            Event::Key { key, pressed: true, .. } => Some(*key),
            _ => None,
        });
        match pressed? {
            Key::ArrowUp => nth.checked_sub(1),
            Key::ArrowDown => Some(nth + 1),
            Key::Home => Some(0),
            Key::End => Some(many - 1),
            _ => None,
        }
    });
    to.filter(|to| *to != nth && *to < many)
}

/// Puts the account of `from` at the place of `to`.
pub fn put(store: &Store, quotas: &[&Quota], (from, to): (usize, usize), orders: &mut Vec<Order>) {
    let mut ids: Vec<_> = quotas.iter().map(|quota| quota.account_id.clone()).collect();
    let moved = ids.remove(from);
    ids.insert(to, moved);
    orders.push(Order::Set("quotaOrder", ordered(store, ids)));
}

/// Moves the rows of a list whose handles are these.
pub fn rows(ui: &Ui, theme: &Theme, store: &Store, quotas: &[&Quota], rows: &[Response], orders: &mut Vec<Order>) {
    let begun = rows.iter().position(Response::drag_started);
    if let Some(begun) = begun {
        ui.data_mut(|data| data.insert_temp(held(), quotas[begun].account_id.clone()));
    }
    let mut wish = rows.iter().enumerate().find_map(|(nth, row)| Some((nth, asked(ui, row, nth, rows.len())?)));
    let id = ui.data(|data| data.get_temp::<String>(held()));
    if let Some(from) = id.and_then(|id| quotas.iter().position(|quota| quota.account_id == id)) {
        let ring =
            |place: Rect, ink| ui.painter().rect_stroke(place, RADIUS_LG, Theme::hairline(ink), StrokeKind::Inside);
        ring(rows[from].rect, theme.muted);
        let pointer = ui.input(|input| input.pointer.latest_pos());
        let over =
            pointer.and_then(|at| rows.iter().position(|row| row.rect.contains(at))).filter(|over| *over != from);
        if let Some(over) = over {
            ring(rows[over].rect, theme.accent);
        }
        if ui.input(|input| !input.pointer.any_down()) {
            ui.data_mut(|data| data.remove::<String>(held()));
            wish = over.map(|over| (from, over));
        }
    }
    if let Some(wish) = wish {
        put(store, quotas, wish, orders);
    }
}
