//! What the keyboard does in the window, besides writing.

use super::{App, Order, Shown, View};
use crate::{composer, search::Sought, sheet::Setter, theme::Theme};
use egui::{Context, Event, Key, Modifiers, Popup, Ui};

impl App {
    pub(super) fn keys(&mut self, ui: &Ui, set: &Setter, orders: &mut Vec<Order>) {
        let pressed = |modifiers, key| ui.input_mut(|input| input.consume_key(modifiers, key));
        if pressed(Modifiers::ALT, Key::ArrowUp) {
            self.step(ui.ctx(), -1);
        }
        if pressed(Modifiers::ALT, Key::ArrowDown) {
            self.step(ui.ctx(), 1);
        }
        if pressed(Modifiers::ALT, Key::ArrowLeft) {
            self.back();
        }
        if pressed(Modifiers::ALT, Key::ArrowRight) {
            self.forward();
        }
        if pressed(Modifiers::COMMAND, Key::S) {
            self.sidebar.kept.hidden = !self.sidebar.kept.hidden;
        }
        if pressed(Modifiers::COMMAND, Key::K) {
            orders.push(Order::Seek(Sought::Conversation));
        }
        let view = View { set, store: &self.store, shown: self.shown, wave: false };
        if pressed(Modifiers::COMMAND, Key::N) {
            orders.extend(view.next().map(Order::Show));
        }
        // What is written elsewhere has its own keys.
        if ui.memory(|memory| memory.focused().is_some_and(|focused| focused != composer::field())) {
            return;
        }
        self.digit(ui, orders);
        let running = self.store.open.as_ref().is_some_and(|open| open.running().is_some());
        let covered = self.looked.is_some() || self.trying || Popup::is_any_open(ui.ctx());
        if running && !covered && pressed(Modifiers::NONE, Key::Escape) {
            orders.push(Order::Stop);
        }
    }

    /// A digit is the option it stands for, as long as nothing is written. Its key is not looked at, since many
    /// keyboards write digits with Shift.
    fn digit(&self, ui: &Ui, orders: &mut Vec<Order>) {
        let digit = |event: &Event| match event {
            Event::Text(text) => text.parse::<usize>().ok().filter(|digit| (1..10).contains(digit)),
            _ => None,
        };
        let Some(typed) = ui.input(|input| input.events.iter().find_map(digit)) else { return };
        let option = self.question().and_then(|asked| asked.options.get(typed - 1));
        let Some(option) = option.filter(|_| self.composer.is_blank(self.shown)) else { return };
        ui.input_mut(|input| input.events.retain(|event| digit(event).is_none()));
        orders.push(Order::Pick(option.id.clone()));
    }

    /// The conversation `by` places further in the list.
    fn step(&mut self, ctx: &Context, by: isize) {
        let set = &Setter { ctx, theme: Theme::of(ctx), words: self.words };
        let threads = self.sidebar.rows(&View { set, store: &self.store, shown: self.shown, wave: self.wave() });
        let here = threads.iter().position(|thread| Shown::Thread(*thread) == self.shown);
        let to = here.map_or(0, |here| (here as isize + by).rem_euclid(threads.len() as isize) as usize);
        if let Some(thread) = threads.get(to) {
            self.visit(Shown::Thread(*thread));
        }
    }
}
