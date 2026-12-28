//! Where a person looks for words: in every conversation, or in the one on screen.

use super::{App, going::Due};
use crate::{
    ask::Ask,
    find,
    search::{Search, Sought},
    store::{Change, News},
};
use api::{Empty, group, threads};
use egui::Context;

impl App {
    /// The bar of the conversation on screen. Asked for again, it takes the keyboard back.
    pub(super) fn find_here(&mut self, ctx: &Context) {
        let Some(open) = &self.store.open else {
            // Its messages are still on their way.
            self.due = self.shown.thread().map(|_| Due::of(self.shown, "find"));
            return;
        };
        if let Some(find) = self.find.as_mut().filter(|find| find.is_of(open.thread)) {
            find.call();
        } else {
            let held = ctx.memory(egui::Memory::focused);
            self.find = Some(find::Bar::of(open, &mut self.timeline, held));
        }
    }

    pub(super) fn seek(&mut self, sought: Sought) {
        // Asked for again, it stays as it is, with what is written.
        if sought == Sought::Project && self.search.as_ref().is_some_and(Search::is_of_homes) {
            return;
        }
        // From a page, it is about the conversation that the page covers.
        let here = self.behind().is_some_and(|(_, shown)| shown.thread().is_some());
        self.search = Some(Search::of(sought, self.sidebar.projects(), here));
        // Those that were put away are found too.
        let all = threads::ListParams { project_id: None, include_archived: true };
        self.link.learn::<threads::List>(all, |list| News::read(Ok(list), Change::PutAway));
        // So are the machines of the group.
        Ask::learn::<group::Get>(Empty {}).run(&self.link);
    }
}
