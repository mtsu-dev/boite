//! The lines of a card of the list, and how tall each is.

use super::{LINE, SMALL, Sidebar};
use crate::{
    app::{Reached, Seat, View},
    card::head::Room,
    drafts,
    order::{Card, Part, Row},
    people, phone,
    phrases::Counted,
    row,
    theme::FRAME_GAP,
    times::local,
};
use api::{MochiId, Time};
use egui::Id;

/// A line of a card.
pub(super) enum Line<'a> {
    Row(&'a Row),
    /// A subagent of a row above, and the mochi that both are under.
    Member(&'a Row, Option<(Seat, MochiId)>),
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

/// What the line of this one is known by. Two machines can have one of the same id.
pub(super) fn place(row: &Row) -> Id {
    row::id(row.thread).with(row.seat)
}

impl Line<'_> {
    /// What it is known by in its card, whatever comes over it.
    pub fn id(&self) -> Id {
        match self {
            Self::Row(row) | Self::Member(row, _) => place(row),
            Self::Count(what, _) => Id::unique(("count", what)),
            Self::More(..) => Id::unique("more"),
            Self::Part(what, _) => Id::unique(("part", what)),
            Self::Day(at) => Id::unique(("day", local(*at).date_naive())),
            Self::Unsent(entry) => Id::unique(("unsent", entry.shown)),
            Self::Away => Id::unique("away"),
            Self::Shared(shared) => shared.id(),
            Self::Nothing => Id::unique("nothing"),
        }
    }

    pub fn height(&self, view: &View) -> f32 {
        match self {
            Self::Row(row) => row::height(row, view),
            Self::Member(..) | Self::Count(..) | Self::Nothing => SMALL,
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
            let shared = self.share(card, view);
            lines.extend(shared.own.into_iter().flat_map(|row| self.with_crew(row)));
            let folded = shared.folded.len();
            lines.extend((folded > 0).then_some(Line::More(folded, shared.whole)));
            lines.extend(people::under(view, project.id).into_iter().map(Line::Shared));
            let says = self.before(card).map_or_else(|| self.says_working(card, view), |before| before.working);
            lines.extend(says.then_some(Line::Count(Counted::Working, counts.working)));
            if open.working {
                lines.extend(shared.apart.into_iter().flat_map(|row| self.with_crew(row)));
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

    /// Whether a line of its own says how many are at work.
    pub(super) fn says_working(&self, card: &Card, view: &View) -> bool {
        let Some(project) = card.project.and_then(|id| view.store.project(id)) else { return false };
        let (open, counts) = (self.open(card), self.counts(project, card));
        let is_told = Room(self.side() - FRAME_GAP).has_working() || counts.needs() == 0 && !open.under;
        open.grouped && counts.working > 0 && !is_told
    }

    /// A conversation, and its subagents once they were asked for, as long as it has the chip that folds them, or as the
    /// pointer is on one.
    pub(super) fn with_crew<'a>(&'a self, row: &'a Row) -> impl Iterator<Item = Line<'a>> {
        let is_open = |crew: &&Vec<Row>| {
            self.crews.contains(&row.thread) && (row.crew > 0 || crew.iter().any(|row| Some(place(row)) == self.under))
        };
        let crew = self.listing.crews.get(&row.thread).filter(is_open);
        [Line::Row(row)].into_iter().chain(crew.into_iter().flatten().map(|one| Line::Member(one, row.desk)))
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
pub(super) fn is_quietly_busy(view: &View, row: &Row) -> bool {
    let store = view.store;
    let kept = store.unsent.contains(&row.thread) || store.thread(row.thread).is_some_and(|thread| thread.pinned);
    row.state.is_busy() && !kept
}
