//! What becomes of the tabs as the person goes from one conversation to another.

use super::{App, Machines, Shown};
use crate::tabs::{self, Tab, Wish};
use egui::Context;

impl App {
    /// They go with what is on screen, and one whose conversation is gone goes too.
    pub(super) fn keep_tabs(&mut self) {
        let machines = Machines::of(&self.hub, &self.store, self.shown);
        let tabs = &mut self.sidebar.kept.tabs;
        if let Ok(shown) = tabs::on_screen(&self.store, self.shown) {
            tabs.follow(shown.as_ref());
        }
        tabs.keep(|tab| tabs::stays(tab, machines, self.hub.grouped));
        let open = tabs.all().iter().filter_map(|tab| Some((machines.seat(&tab.core)?, tab.thread)));
        if !self.hub.tabs.iter().copied().eq(open.clone()) {
            self.hub.tabs = open.collect();
        }
    }

    pub(super) fn tab(&mut self, ctx: &Context, wish: Wish) {
        let machines = Machines::of(&self.hub, &self.store, self.shown);
        let shown = tabs::on_screen(&self.store, self.shown).ok().flatten();
        let tabs = &mut self.sidebar.kept.tabs;
        let (Wish::Open(seat, thread) | Wish::Close(seat, thread)) = wish;
        let Some(core) = machines.store(seat).map(|store| store.core.clone()) else { return };
        let tab = Tab { core, thread };
        let to = match (wish, &shown) {
            (Wish::Open(..), Some(shown)) => return tabs.open(shown, &tab),
            (Wish::Open(..), None) => Some(tab),
            (Wish::Close(..), shown) => tabs.close(&tab, shown.as_ref()),
        };
        if let Some((seat, to)) = to.and_then(|to| Some((machines.seat(&to.core)?, to.thread))) {
            self.head(seat, Shown::Thread(to));
            ctx.request_repaint();
        }
    }
}
