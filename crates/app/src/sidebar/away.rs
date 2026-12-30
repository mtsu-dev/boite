//! When nothing stands at the left: the list was put away, or there is nothing to list yet.

use super::Sidebar;
use crate::{
    app::{Machines, Seat},
    store::Store,
};

impl Sidebar {
    pub fn is_away(&self, machines: Machines) -> bool {
        self.listed_alone().map_or_else(|| self.kept.hidden || self.is_bare(machines), |listed| !listed)
    }

    /// Before the first project the list has nothing to show, unless a person asked for it.
    pub fn is_bare(&self, machines: Machines) -> bool {
        let is_empty = |(_, store): (Seat, &Store)| {
            let empty = store.projects.is_empty() && store.drafts.is_empty() && store.mochis.is_empty();
            store.is_told() && empty && store.threads.iter().next().is_none()
        };
        !self.wanted && machines.stores().all(is_empty)
    }

    pub fn turn(&mut self, machines: Machines) {
        if let Some(listed) = self.listed_alone() {
            return self.lists(!listed);
        }
        (self.kept.hidden, self.wanted) = (!self.is_away(machines), true);
    }
}
