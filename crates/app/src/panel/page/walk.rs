//! The rows by the keyboard: from one to the next, to the first and the last, in a folder and out of it.

use super::{Item, Page};
use crate::app::Order;
use egui::{EventFilter, Key, Modifiers, Ui};

const KEYS: [Key; 6] = [Key::ArrowDown, Key::ArrowUp, Key::Home, Key::End, Key::ArrowRight, Key::ArrowLeft];

impl Page {
    /// Goes where a key says while the keyboard is in a row. Comes before the rows are drawn.
    pub fn walk(&mut self, ui: &Ui, orders: &mut Vec<Order>) {
        let Some((at, button)) = self.held.filter(|(_, button)| ui.memory(|memory| memory.has_focus(*button))) else {
            return;
        };
        let keeps = EventFilter { horizontal_arrows: true, vertical_arrows: true, ..EventFilter::default() };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(button, keeps));
        let pressed = |key: &Key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, *key));
        let Some((key, row)) = KEYS.into_iter().find(pressed).zip(self.rows.get(at)) else { return };
        let folder = row.row.as_ref().and_then(|row| row.folder);
        let to = match (key, folder) {
            (Key::ArrowRight, Some(false)) | (Key::ArrowLeft, Some(true)) => {
                return orders.extend(row.row.as_ref().and_then(|row| row.order.clone()));
            }
            (Key::ArrowDown | Key::ArrowRight, _) => self.after(at + 1),
            (Key::ArrowUp, _) => self.before(at, Item::is_pressed),
            (Key::ArrowLeft, _) => self.before(at, |item| item.is_pressed() && item.depth() < row.depth()),
            (Key::Home, _) => self.after(0),
            _ => self.before(self.rows.len(), Item::is_pressed),
        };
        self.sought = to;
        if let Some(to) = to {
            let button = self.rows[to].named(self.scope);
            ui.memory_mut(|memory| memory.request_focus(button));
        }
    }

    fn after(&self, from: usize) -> Option<usize> {
        (from..self.rows.len()).find(|nth| self.rows[*nth].is_pressed())
    }

    fn before(&self, from: usize, is: impl Fn(&Item) -> bool) -> Option<usize> {
        (0..from).rev().find(|nth| is(&self.rows[*nth]))
    }

    /// Where the rows have to be for the one the keyboard went to, when that is not in view.
    pub(super) fn sought(&mut self) -> Option<f32> {
        let at = self.sought.take()?;
        let top = self.rows.get(..at)?.iter().map(Item::tall).sum::<f32>();
        let bottom = top + self.rows.get(at)?.tall();
        if top < self.seen.min { Some(top) } else { (bottom > self.seen.max).then_some(bottom - self.seen.span()) }
    }
}

impl Item {
    /// Whether it has a button: a part of the surface, or a row that does something.
    fn is_pressed(&self) -> bool {
        self.row.as_ref().map_or(self.breaks, |row| row.order.is_some())
    }

    fn depth(&self) -> usize {
        self.row.as_ref().map_or(0, |row| row.depth)
    }
}
