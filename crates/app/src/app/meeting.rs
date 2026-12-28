//! What the window asks of the core about the contacts, and when: nothing while they are off, and nothing of a
//! conversation that is not on screen.

use super::{App, Shown};
use crate::people::{self, Heard, People, Which, Wish};
use egui::Context;

impl App {
    /// Asks for them once they are on, and lets go of all of it once they are off.
    pub(super) fn meet(&mut self) {
        let is_on = people::is_on(&self.store);
        if is_on && !self.store.people.asked {
            self.store.people.asked = true;
            people::ask(&self.link);
        } else if !is_on && self.store.people.asked {
            self.store.people.shares.close(&self.link);
            self.store.people.forget();
        }
    }

    pub(super) fn met(&mut self, heard: Heard) {
        // They were turned off since it was asked.
        if !people::is_on(&self.store) {
            return;
        }
        if let Heard::Shares(said) = heard {
            return self.store.people.shares.hear(*said, &self.link);
        }
        let goes_on = People::goes_on(&heard);
        let changed = matches!(heard, Heard::Changed);
        self.store.people.hear(heard);
        if changed {
            people::ask(&self.link);
            self.store.people.shares.again(&self.link);
            people::tend(&mut self.store, &self.link);
        }
        if self.shown != Shown::People {
            self.store.people.opens(None);
        } else if changed || goes_on {
            self.store.people.read(Which::Since, &self.link);
        }
    }

    pub(super) fn contacts(&mut self, ctx: &Context, wish: Wish) {
        match wish {
            Wish::Go(core) => {
                people::go(ctx, core);
                self.visit(Shown::People);
            }
            Wish::Review(id, core) => {
                people::told(ctx, id);
                people::go(ctx, Some(core));
                self.visit(Shown::People);
            }
            Wish::Told(id) => people::told(ctx, id),
            Wish::Beside => self.sidebar.kept.contacts ^= true,
            Wish::Opens(of) => {
                self.store.people.opens(of);
                self.store.people.read(Which::Last, &self.link);
            }
            Wish::Before => drop(self.store.people.read(Which::Before, &self.link)),
            Wish::Again => {
                people::ask(&self.link);
                self.store.people.read(Which::Since, &self.link);
            }
            Wish::Lists(project, is_wanted) => {
                let list = &mut self.store.people.shares.list;
                if is_wanted {
                    list.insert(project)
                } else {
                    list.remove(&project)
                };
                people::tend(&mut self.store, &self.link);
            }
            Wish::Page(projects) => {
                self.store.people.shares.page = projects;
                people::tend(&mut self.store, &self.link);
            }
            Wish::Looks(scope) => {
                (self.store.people.shares.over, self.store.people.shares.read) = (scope, None);
                people::tend(&mut self.store, &self.link);
            }
            Wish::Reads(target, before) => self.store.people.shares.read(target, before, &self.link),
            Wish::Turns(id, after) => self.store.people.shares.turns(&id, after, &self.link),
        }
    }
}
