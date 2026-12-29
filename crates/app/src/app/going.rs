//! Where the keys take a person: along the list, and back to the conversation that a page covers.

use super::{App, Seat, Shown, View};
use crate::{
    card, composer,
    order::{asleep_until, needs, spoken},
    sheet::Setter,
    theme::Theme,
};
use api::{ThreadId, Time};
use egui::{Context, Popup};

/// The commands that go along the list. They have the arrows, as many other things do.
const ALONG: [&str; 6] =
    ["thread-previous", "thread-next", "waiting-previous", "waiting-next", "project-previous", "project-next"];

/// A command that waits for what it is about to be on screen.
pub(super) struct Due {
    shown: Shown,
    id: String,
}

impl Due {
    pub fn of(shown: Shown, id: &str) -> Self {
        Self { shown, id: id.into() }
    }
}

impl App {
    /// Whether the keys may do this now. What asks something over the window has them all, what goes along the list
    /// leaves the arrows to what has them, and those of the box are for who sees it and writes nowhere else.
    pub(super) fn may(&self, ctx: &Context) -> impl Fn(&str) -> bool + use<> {
        let covered = self.is_covered(ctx);
        // These lie over the window too, and ask nothing.
        let is_open = self.search.is_some() || self.looked.is_some() || self.large.is_some() || self.sheet.is_some();
        let asks = self.sure.is_some() || self.folders.is_some() || self.imports.is_some() || covered && !is_open;
        let writes = ctx.text_edit_focused() && !ctx.memory(|memory| memory.has_focus(composer::field()));
        let lists = Popup::is_any_open(ctx);
        let (taken, away) = (covered || writes || self.composer.suggest.open || lists, writes || is_open || lists);
        move |id| {
            !asks
                && !(taken && ALONG.contains(&id))
                && !(covered && id == "focus-composer")
                && !(away && matches!(id, "stash" | "send-and-draft"))
        }
    }

    /// Whether a page is on screen, in the place of a conversation.
    const fn is_paged(&self) -> bool {
        matches!(self.shown, Shown::Settings(_) | Shown::Activity | Shown::Incidents | Shown::People)
    }

    /// What is on screen, or was before the page that is.
    pub(super) fn behind(&self) -> Option<(Seat, Shown)> {
        if !self.is_paged() {
            return Some((self.hub.seat, self.shown));
        }
        let is_page = |shown| {
            matches!(shown, Shown::Settings(_) | Shown::Activity | Shown::Incidents | Shown::People | Shown::Nothing)
        };
        self.past.iter().rev().copied().find(|(_, shown)| !is_page(*shown))
    }

    /// The same, for what is drawn from it.
    pub(super) fn beneath<'a>(&self, view: &View<'a>) -> View<'a> {
        let under = self.behind().and_then(|(seat, shown)| Some(View { shown, ..view.at(seat)? }));
        under.unwrap_or(*view)
    }

    /// Brings back the conversation that a page covers, and does this once it is there. Says whether there is one: what
    /// is not about the box needs one that was sent.
    pub(super) fn uncovers(&mut self, ctx: &Context, id: &str) -> bool {
        let is_of_box = matches!(id, "stash" | "send-and-draft" | "focus-composer");
        let is_of_thread = matches!(
            id,
            "find"
                | "rename"
                | "panel"
                | "changes"
                | "files"
                | "browser"
                | "tasks"
                | "trace"
                | "subagents"
                | "terminal"
                | "copy-answer"
        );
        if !self.is_paged() || !is_of_box && !is_of_thread {
            return false;
        }
        let Some((seat, shown)) = self.behind().filter(|(_, shown)| is_of_box || shown.thread().is_some()) else {
            return false;
        };
        self.head(seat, shown);
        self.due = Some(Due::of(self.shown, id));
        ctx.request_repaint();
        true
    }

    /// Does what waited for a conversation, once it is there.
    pub(super) fn dues(&mut self, ctx: &Context) {
        let there = |due: &Due| self.store.open.is_some() || !matches!(&*due.id, "find" | "copy-answer");
        if self.due.as_ref().is_none_or(|due| due.shown == self.shown && !there(due)) {
            return;
        }
        if let Some(due) = self.due.take().filter(|due| due.shown == self.shown) {
            self.does(ctx, &due.id, true);
        }
    }

    /// The conversation before this one or after it: in the list, among those that wait for the person, or the newest
    /// of another project.
    pub(super) fn step(&mut self, ctx: &Context, id: &str) -> Option<()> {
        let (among, way) = id.rsplit_once('-')?;
        let set = &Setter { ctx, theme: &Theme::of(ctx), words: self.words };
        let (all, forward) = (self.view(set), way == "next");
        let view = self.beneath(&all);
        let rows = self.sidebar.rows(&all);
        let from = view.shown.thread().map(|thread| (view.seat, thread));
        let to = match among {
            "project" => {
                let projects = self.sidebar.drawn();
                // One with nothing to open has the keyboard on its name, and is gone on from.
                let held = ctx.memory(|memory| memory.focused());
                let held = projects.iter().position(|(_, project)| held == Some(card::id(*project)));
                let project = view.project().filter(|_| from.is_some() || view.shown.draft().is_some());
                let here = projects.iter().position(|one| project.is_some_and(|project| *one == (view.seat, project)));
                let (seat, project) = *around(&projects, held.or(here), forward)?;
                let store = all.machines.store(seat)?;
                let own = rows.iter().filter(|(of, _)| *of == seat).filter_map(|(_, id)| store.thread(*id));
                let own = own.filter(|thread| thread.project_id == Some(project));
                let Some(newest) = own.max_by_key(|thread| spoken(thread)) else {
                    let id = self.sidebar.goes_to(project);
                    ctx.memory_mut(|memory| memory.request_focus(id));
                    return Some(());
                };
                (seat, newest.id)
            }
            "waiting" => {
                let waits = |(seat, id): &(Seat, ThreadId)| {
                    let store = all.machines.store(*seat);
                    store.is_some_and(|store| store.thread(*id).is_some_and(needs) || store.request(*id).is_some())
                };
                // Those that the list does not draw come after the others.
                let now = Time::now();
                let hidden = all.machines.stores().flat_map(|(seat, store)| {
                    let own =
                        store.threads.iter().filter(|thread| !thread.archived && thread.parent_thread_id.is_none());
                    let own = own.filter(move |thread| asleep_until(thread, now).is_none());
                    own.map(move |thread| (seat, thread.id))
                });
                let hidden: Vec<_> = hidden.filter(|one| !rows.contains(one)).collect();
                let waiting: Vec<_> = rows.into_iter().chain(hidden).filter(waits).collect();
                *around(&waiting, waiting.iter().position(|one| Some(*one) == from), forward)?
            }
            _ => *around(&rows, rows.iter().position(|one| Some(*one) == from), forward)?,
        };
        self.head(to.0, Shown::Thread(to.1));
        self.composer.called = true;
        Some(())
    }
}

/// The one after this in a list, or before it, and round. From none of them, the first or the last.
fn around<T>(all: &[T], here: Option<usize>, forward: bool) -> Option<&T> {
    let last = all.len().checked_sub(1)?;
    all.get(match here {
        None => {
            if forward {
                0
            } else {
                last
            }
        }
        Some(here) if forward => {
            if here == last {
                0
            } else {
                here + 1
            }
        }
        Some(here) => here.checked_sub(1).unwrap_or(last),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_goes_round_and_begins_at_the_end_it_comes_from() {
        let step = |here, forward| around(&["a", "b", "c"], here, forward).copied();
        assert_eq!([step(Some(2), true), step(Some(0), false)], [Some("a"), Some("c")]);
        assert_eq!([step(None, true), step(None, false)], [Some("a"), Some("c")]);
        assert_eq!(around::<u8>(&[], None, true), None);
    }
}
