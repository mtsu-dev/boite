//! The places of what is listed, which stay while the pointer is over the page: what comes goes last in its part, and what
//! goes leaves its room, so that no other request comes under a pointer that is about to press.

use super::{Entry, Wants};
use crate::form::Form;
use api::ThreadId;
use egui::{Id, Rect, Ui, vec2};

#[derive(Clone, Default)]
pub(super) struct Hold {
    /// The frame that was drawn last.
    frame: u64,
    /// The conversations of each part, and how tall they are.
    parts: [Vec<(ThreadId, f32)>; 2],
    /// Whether the pointer was over them already.
    pub is_held: bool,
    /// The kinds that can be picked, when they are shown.
    pub kinds: Vec<Wants>,
    renews: bool,
}

fn id() -> Id {
    Id::unique("activity places")
}

impl Hold {
    /// What was drawn, while the pointer stays over it.
    pub fn of(ui: &Ui, page: Rect) -> Self {
        // A menu over the page holds it too.
        let over = ui.input(|input| input.pointer.latest_pos()).is_some_and(|at| page.contains(at));
        let frame = ui.ctx().cumulative_frame_nr();
        let last = ui.data(|data| data.get_temp::<Self>(id())).filter(|last| over && last.frame + 1 >= frame);
        Self { frame, is_held: last.is_some(), ..last.unwrap_or_default() }
    }

    pub fn has(&self, part: usize) -> bool {
        !self.parts[part].is_empty()
    }

    /// Has the list begin again with the next frame.
    pub fn renew(&mut self) {
        self.renews = true;
    }

    /// Draws a part of the list. Says whether nothing is in it.
    pub fn show(&mut self, form: &mut Form, part: usize, entries: &[Entry]) -> bool {
        let known = &mut self.parts[part];
        let new = entries.iter().filter(|entry| known.iter().all(|(id, _)| *id != entry.thread.id));
        let new: Vec<_> = new.map(|entry| (entry.thread.id, 0.0)).collect();
        known.extend(new);
        for (id, tall) in known.iter_mut() {
            let is = entries.iter().find(|entry| entry.thread.id == *id).map_or(0.0, |entry| entry.show(form));
            // One that waits for its next request says nothing of it for a moment.
            if is < *tall {
                form.ui.allocate_space(vec2(form.ui.available_width(), *tall - is));
            }
            *tall = is.max(*tall);
        }
        known.is_empty()
    }

    pub fn keep(mut self, ui: &Ui) {
        if std::mem::take(&mut self.renews) {
            self.parts = Default::default();
        }
        ui.data_mut(|data| data.insert_temp(id(), self));
    }
}
