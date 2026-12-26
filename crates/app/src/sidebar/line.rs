//! The lines of a card of the list, and how tall each is.

use super::{LINE, SMALL};
use crate::{drafts, order::Row, row, store::Store};
use api::Time;

/// A line of a card.
pub(super) enum Line<'a> {
    Row(&'a Row),
    /// A subagent of the row above.
    Member(&'a Row),
    /// Those at work, when the head has no room to say how many.
    Works(usize),
    More(usize),
    /// The name of those that follow, or their day.
    Part(&'static str),
    Day(Time),
    /// A conversation that is not sent yet.
    Unsent(&'a drafts::Entry),
}

impl Line<'_> {
    pub fn height(&self, store: &Store) -> f32 {
        match self {
            Self::Row(row) => row::height(row, store),
            Self::Member(_) | Self::Works(_) | Self::Part(_) | Self::Day(_) => SMALL,
            Self::More(_) => LINE,
            Self::Unsent(_) => drafts::LINE,
        }
    }
}
