//! A field whose text goes to the core only when a person says so, by Enter or by a button. It stays there until the
//! core took it: what is refused can be corrected.

use super::{CONTROL, Field, Form};
use crate::{facts::Mark, sheet::Look, texts::CANCEL};
use egui::{Key, Rect};

/// What a person did with such a field.
pub enum Sent {
    Nothing,
    /// They are done with it, and it says what it said before.
    Same,
    /// It goes. [`Form::entrust`] has to be told, once nothing is wrong with it.
    Goes(String),
    /// The core took it.
    Taken,
}

impl Form<'_> {
    /// The field for who has a place for it, and a button of their own that says whether it `goes`.
    pub fn sends_at(&mut self, place: Rect, name: &str, value: &str, look: Field, goes: bool) -> Sent {
        let goes = goes || self.enters(name);
        if self.settle(name) {
            return Sent::Taken;
        }
        self.write(place, name, value, Field { stays: true, ..look });
        self.gone(name, value, goes)
    }

    /// The same as a line, with its buttons under it once something is written.
    pub fn sends(&mut self, name: &str, about: &str, value: &str, look: Field, does: &str) -> Option<String> {
        let mut goes = self.enters(name);
        self.settle(name);
        self.field(name, about, value, Field { stays: true, ..look });
        let mut leaves = false;
        if self.held(name).is_some_and(|text| text.trim() != value) {
            let cancel = self.view.set.words.say(CANCEL);
            self.part(("sends", name), true, |form| {
                let rect = form.more(CONTROL + 8.0);
                let (mut right, middle) = (rect.right(), rect.top() + CONTROL / 2.0);
                goes |= form.end(&mut right, middle, (None, does), Look::Outline).clicked();
                leaves = form.end(&mut right, middle, (None, cancel), Look::Bare).clicked();
            });
        }
        if leaves {
            self.forget(name);
        }
        match self.gone(name, value, goes) {
            Sent::Goes(text) => Some(text),
            _ => None,
        }
    }

    /// What is in the field is on its way under this mark, and leaves the field once the core took it.
    pub fn entrust(&mut self, name: &str) -> Mark {
        let (id, mark) = (self.key(name).with("sent"), Mark::next());
        let text = self.held(name).unwrap_or_default().to_string();
        self.ui.data_mut(|data| data.insert_temp(id, (mark, text)));
        mark
    }

    fn enters(&self, name: &str) -> bool {
        self.has(name) && self.ui.input(|input| input.key_pressed(Key::Enter))
    }

    fn gone(&mut self, name: &str, value: &str, goes: bool) -> Sent {
        if !goes {
            return Sent::Nothing;
        }
        let Some(text) = self.held(name) else { return Sent::Same };
        if text.trim() == value {
            self.forget(name);
            return Sent::Same;
        }
        // A second press does not send it twice.
        if self.under_way(name).is_some_and(|(_, sent)| sent == text) {
            return Sent::Nothing;
        }
        Sent::Goes(text.trim().into())
    }

    fn under_way(&self, name: &str) -> Option<(Mark, String)> {
        self.ui.data(|data| data.get_temp(self.key(name).with("sent")))
    }

    /// Empties the field when the core took what is in it. What was written since stays.
    fn settle(&mut self, name: &str) -> bool {
        let Some((mark, text)) = self.under_way(name) else { return false };
        let Some(taken) = self.view.store.facts.taken(mark) else { return false };
        self.ui.data_mut(|data| data.remove::<(Mark, String)>(self.key(name).with("sent")));
        let leaves = taken && self.held(name) == Some(&*text);
        if leaves {
            self.forget(name);
        }
        leaves
    }
}
