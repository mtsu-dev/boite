//! Where a person looks for words: in every conversation, or in the one on screen.

use super::App;
use crate::{
    ask::Ask,
    find,
    search::{Search, Sought},
};
use api::{Empty, group};
use egui::Context;

impl App {
    /// The bar of the conversation on screen. Asked for again, it takes the keyboard back.
    pub(super) fn find_here(&mut self, ctx: &Context) {
        let Some(open) = &self.store.open else { return };
        if let Some(find) = self.find.as_mut().filter(|find| find.is_of(open.thread)) {
            find.call();
        } else {
            let held = ctx.memory(egui::Memory::focused);
            self.find = Some(find::Bar::of(open, &self.timeline, held));
        }
    }

    pub(super) fn seek(&mut self, sought: Sought) {
        self.search = Some(Search::of(sought));
        // Those that were put away are found too.
        self.put_away(None);
        // So are the machines of the group.
        Ask::learn::<group::Get>(Empty {}).run(&self.link);
    }
}
