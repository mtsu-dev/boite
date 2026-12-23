//! How the shells of a conversation sit in its drawer: in tabs, each one shell or a few side by side. The shells are the
//! core's; the window remembers where they show.

use api::{ThreadId, terminals::MOST};
use serde::{Deserialize, Serialize};

/// The most shells of a tab, and the least share of it that one is dragged down to.
pub const PANES: usize = 4;
const LEAST: f32 = 0.12;
pub const TALL: f32 = 280.0;
/// Of how many conversations it is remembered.
const KEPT: usize = 100;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Decks {
    pub tall: f32,
    of: Vec<(ThreadId, Deck)>,
}

impl Default for Decks {
    fn default() -> Self {
        Self { tall: TALL, of: Vec::new() }
    }
}

impl Decks {
    pub fn of(&self, thread: ThreadId) -> Option<&Deck> {
        self.of.iter().find(|(of, _)| *of == thread).map(|(_, deck)| deck)
    }

    /// That of a conversation, which becomes the last one used.
    pub fn at(&mut self, thread: ThreadId) -> &mut Deck {
        let known = self.of.iter().position(|(of, _)| *of == thread).map(|at| self.of.remove(at));
        self.of.push(known.unwrap_or_else(|| (thread, Deck::default())));
        self.of.drain(..self.of.len().saturating_sub(KEPT));
        let last = self.of.len() - 1;
        &mut self.of[last].1
    }
}

/// The shells by their number, and the one that has the keyboard, whose tab is in front.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Deck {
    pub open: bool,
    pub tabs: Vec<Tab>,
    pub at: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Tab {
    /// Each with its share of the room.
    pub panes: Vec<(u8, f32)>,
    /// One over the other, not side by side.
    pub stacked: bool,
}

impl Tab {
    pub fn has(&self, shell: u8) -> bool {
        self.panes.iter().any(|(pane, _)| *pane == shell)
    }

    /// Moves the line after a pane to this share of the two it parts.
    pub fn part(&mut self, nth: usize, share: f32) {
        let both = self.panes[nth].1 + self.panes[nth + 1].1;
        let share = share.clamp(LEAST, 1.0 - LEAST);
        (self.panes[nth].1, self.panes[nth + 1].1) = (both * share, both * (1.0 - share));
    }
}

impl Deck {
    pub fn front(&self) -> usize {
        self.tabs.iter().position(|tab| tab.has(self.at)).unwrap_or(0)
    }

    pub fn shells(&self) -> impl Iterator<Item = u8> {
        self.tabs.iter().flat_map(|tab| &tab.panes).map(|(shell, _)| *shell)
    }

    /// The number of the next shell: the lowest that none has.
    pub fn next(&self) -> Option<u8> {
        (1..=MOST).find(|number| self.shells().all(|shell| shell != *number))
    }

    pub fn add(&mut self, shell: u8) {
        self.tabs.push(Tab { panes: vec![(shell, 1.0)], stacked: false });
        self.at = shell;
    }

    /// Puts a shell after the one that has the keyboard.
    pub fn split(&mut self, shell: u8, stacked: bool) {
        let (front, at) = (self.front(), self.at);
        let Some(tab) = self.tabs.get_mut(front) else {
            return self.add(shell);
        };
        let after = tab.panes.iter().position(|(pane, _)| *pane == at).map_or(0, |at| at + 1);
        tab.panes.insert(after, (shell, 1.0));
        let share = 1.0 / tab.panes.len() as f32;
        tab.panes.iter_mut().for_each(|pane| pane.1 = share);
        (tab.stacked, self.at) = (stacked, shell);
    }

    /// Takes a shell away. The one that comes in its place has the keyboard.
    pub fn remove(&mut self, shell: u8) {
        let Some(front) = self.tabs.iter().position(|tab| tab.has(shell)) else {
            return;
        };
        let panes = &mut self.tabs[front].panes;
        let nth = panes.iter().position(|(pane, _)| *pane == shell).unwrap_or(0);
        let left = 1.0 - panes.remove(nth).1;
        panes.iter_mut().for_each(|pane| pane.1 /= left);
        let beside = panes.get(nth).or_else(|| panes.last()).map(|(pane, _)| *pane);
        self.tabs.retain(|tab| !tab.panes.is_empty());
        if self.at == shell {
            let tab = self.tabs.get(front).or_else(|| self.tabs.last());
            self.at = beside.or_else(|| Some(tab?.panes[0].0)).unwrap_or_default();
        }
        self.open &= !self.tabs.is_empty();
    }

    /// Goes to a tab further on, around the end.
    pub fn step(&mut self, by: isize) {
        if !self.tabs.is_empty() {
            let to = (self.front() as isize + by).rem_euclid(self.tabs.len() as isize);
            self.at = self.tabs[to as usize].panes[0].0;
        }
    }

    /// Follows the shells that run: one that ended goes, and one opened elsewhere has a tab. There is always one.
    pub fn follow(&mut self, running: &[u8]) {
        let (open, at) = (self.open, self.at);
        for gone in self.shells().filter(|shell| !running.contains(shell)).collect::<Vec<_>>() {
            self.remove(gone);
        }
        for new in running.iter().filter(|new| self.shells().all(|shell| shell != **new)).copied().collect::<Vec<_>>() {
            self.add(new);
        }
        if self.tabs.is_empty() {
            self.add(1);
        }
        self.open = open;
        if self.shells().any(|shell| shell == at) {
            self.at = at;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panes(deck: &Deck) -> Vec<Vec<u8>> {
        deck.tabs.iter().map(|tab| tab.panes.iter().map(|(shell, _)| *shell).collect()).collect()
    }

    #[test]
    fn shells_open_beside_each_other_and_close() {
        let mut deck = Deck { open: true, ..Deck::default() };
        deck.follow(&[]);
        assert_eq!((panes(&deck), deck.at), (vec![vec![1]], 1), "there is always one");
        deck.split(2, false);
        deck.add(3);
        deck.at = 1;
        deck.split(4, true);
        assert_eq!((panes(&deck), deck.at, deck.next()), (vec![vec![1, 4, 2], vec![3]], 4, Some(5)));
        deck.tabs[0].part(0, 0.0);
        assert!((deck.tabs[0].panes[0].1 - LEAST * 2.0 / 3.0).abs() < 0.001, "a pane keeps some room");
        deck.remove(4);
        assert_eq!((deck.at, deck.next()), (2, Some(4)), "the one after it has the keyboard");
        assert!((deck.tabs[0].panes.iter().map(|pane| pane.1).sum::<f32>() - 1.0).abs() < 0.001);
        deck.step(1);
        assert_eq!(deck.at, 3);
        deck.step(1);
        assert_eq!(deck.at, 1, "after the last tab comes the first");
        deck.follow(&[3, 7]);
        assert_eq!((panes(&deck), deck.at), (vec![vec![3], vec![7]], 7));
        deck.remove(7);
        deck.remove(3);
        assert!(!deck.open, "the drawer goes with its last shell");
    }
}
