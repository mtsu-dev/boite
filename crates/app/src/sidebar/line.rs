//! The lines of a card of the list, and how tall each is.

use super::{LINE, SMALL, Sidebar};
use crate::{
    app::{Reached, View},
    card::head::Room,
    drafts,
    order::{Card, Part, Row, State},
    people, phone,
    phrases::Counted,
    row,
    theme::FRAME_GAP,
};
use api::Time;

/// How many conversations of a project are shown at least.
const FIRST: usize = 3;

/// A line of a card.
pub(super) enum Line<'a> {
    Row(&'a Row),
    /// A subagent of the row above.
    Member(&'a Row),
    /// How many are in a part of the card, when its head has no room to say it.
    Count(Counted, usize),
    /// How many quiet ones are folded, or were.
    More(usize, bool),
    /// The name of those that follow and how many they are, or their day.
    Part(Counted, usize),
    Day(Time),
    /// A conversation that is not sent yet.
    Unsent(&'a drafts::Entry),
    /// Why the machine of the project cannot be reached.
    Away,
    /// What a contact shares of the project.
    Shared(people::Listed<'a>),
    /// It has no conversation.
    Nothing,
}

impl Line<'_> {
    pub fn height(&self, view: &View) -> f32 {
        match self {
            Self::Row(row) => row::height(row, view),
            Self::Member(_) | Self::Count(..) | Self::Nothing => SMALL,
            Self::Away => 32.0,
            Self::Day(_) => 36.0,
            Self::Part(..) => 35.0,
            Self::More(..) => LINE + if phone::is_on(view.set.ctx) { 16.0 } else { 0.0 },
            Self::Unsent(_) => drafts::tall(view),
            Self::Shared(_) => people::TALL,
        }
    }
}

impl Sidebar {
    /// What a card has under its head, from the top.
    pub(super) fn lines<'a>(&'a self, card: &'a Card, view: &View<'a>) -> Vec<Line<'a>> {
        let mut lines = Vec::new();
        let Some(project) = card.project.and_then(|id| view.store.project(id)) else {
            // They are all shown when they are listed by day.
            let mut days = card.days.iter().peekable();
            for (place, row) in card.rows.iter().enumerate() {
                lines.extend(days.next_if(|(at, _)| *at == place).map(|(_, day)| Line::Day(*day)));
                lines.extend(self.with_crew(row));
            }
            return lines;
        };
        let (open, counts) = (self.open(card), self.counts(project, card));
        let (room, bare) = (Room(self.side() - FRAME_GAP), card.part == Some(Part::Bare));
        if !bare {
            let reached = view.machines.reached(card.seat);
            let is_away = view.machines.is_several() && !matches!(reached, Reached::Ready | Reached::Connecting);
            lines.extend(is_away.then_some(Line::Away));
            lines.extend(people::above(view, project.id).map(Line::Shared));
            lines.extend(drafts::of(view, project.id).map(Line::Unsent));
            self.own(card, view, &mut lines);
            lines.extend(people::under(view, project.id).into_iter().map(Line::Shared));
            let is_told = room.has_working() || counts.needs() == 0 && !open.under;
            lines.extend(
                (open.grouped && counts.working > 0 && !is_told)
                    .then_some(Line::Count(Counted::Working, counts.working)),
            );
            if open.grouped && open.working {
                lines.extend(card.rows.iter().filter(|row| row.state.is_busy()).flat_map(|row| self.with_crew(row)));
            }
        }
        if open.done && counts.done > 0 {
            lines.extend((!bare).then_some(Line::Part(Counted::Done, counts.done)));
            lines.extend(card.done.iter().map(Line::Row));
        }
        if counts.archived > 0 {
            let has_line = !bare && !room.has_archived();
            lines.extend(has_line.then_some(Line::Count(Counted::Archived, counts.archived)));
            if open.archived {
                lines.extend((!bare && !has_line).then_some(Line::Part(Counted::Archived, counts.archived)));
                lines.extend(card.archived.iter().map(Line::Row));
            }
        }
        let is_empty = card.rows.is_empty() && project.archived_threads.unwrap_or_default() == 0;
        if is_empty && !bare && view.store.heard[2] && drafts::of(view, project.id).next().is_none() {
            lines.push(Line::Nothing);
        }
        lines
    }

    /// Its conversations, without those at work that are a part of their own.
    fn own<'a>(&'a self, card: &'a Card, view: &View<'a>, lines: &mut Vec<Line<'a>>) {
        let open = self.open(card);
        // One that was on screen does not leave the list because it was sent something, or because it was left.
        let is_here = |row: &Row| self.stays.rows.contains(&row.thread);
        let is_folded = |row: &Row| is_quietly_busy(view, row) && !is_here(row);
        let is_apart = |row: &Row| open.grouped && if open.working { row.state.is_busy() } else { is_folded(row) };
        let shown: Vec<_> = card.rows.iter().filter(|row| !is_apart(row)).collect();
        let whole = card.project.is_some_and(|project| self.whole.contains(&project));
        // Down to the last one that is not quiet: no row is missing between two of them, and none is folded alone.
        // Where all are shown, the line that folds them is there whatever they are: a click that reads one leaves it.
        let live = |row: &&Row| {
            let pinned = || view.store.thread(row.thread).is_some_and(|thread| thread.pinned);
            row.state != State::Rests || is_here(row) || pinned()
        };
        let first = if whole { None } else { shown.iter().rposition(live) }.map_or(FIRST, |last| FIRST.max(last + 1));
        let folded = if shown.len() > first + 1 { shown.len() - first } else { 0 };
        let count = if whole { shown.len() } else { shown.len() - folded };
        lines.extend(shown.into_iter().take(count).flat_map(|row| self.with_crew(row)));
        lines.extend((folded > 0).then_some(Line::More(folded, whole)));
    }

    /// A conversation, and its subagents once they were asked for, as long as it has the chip that folds them.
    pub(super) fn with_crew<'a>(&'a self, row: &'a Row) -> impl Iterator<Item = Line<'a>> {
        let open = row.crew > 0 && self.crews.contains(&row.thread);
        let crew = self.listing.crews.get(&row.thread).filter(|_| open);
        [Line::Row(row)].into_iter().chain(crew.into_iter().flatten().map(Line::Member))
    }

    /// Whether all it has is at work, so that nothing in it is for the person.
    pub(super) fn is_at_work(&self, view: &View, card: &Card) -> bool {
        let Some(view) = view.at(card.seat) else { return false };
        self.kept.display.group_working
            && !card.rows.is_empty()
            && card.rows.iter().all(|row| is_quietly_busy(&view, row))
    }
}

/// At work, without a pin or something written that keeps it in view.
fn is_quietly_busy(view: &View, row: &Row) -> bool {
    let store = view.store;
    let kept = store.unsent.contains(&row.thread) || store.thread(row.thread).is_some_and(|thread| thread.pinned);
    row.state.is_busy() && !kept
}
