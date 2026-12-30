//! What each surface of the window is drawn from.

use super::{Machines, Seat, Shown};
use crate::{sheet::Setter, store::Store};
use api::{ProjectId, ThreadId, projects::ProjectKind, threads::Thread};

/// What a surface is drawn from.
#[derive(Clone, Copy)]
pub struct View<'a> {
    pub set: &'a Setter<'a>,
    pub store: &'a Store,
    pub shown: Shown,
    /// The machine that the store is of, and all of them.
    pub seat: Seat,
    pub machines: Machines<'a>,
}

impl<'a> View<'a> {
    /// The conversation on screen.
    pub fn thread(&self) -> Option<&'a Thread> {
        self.store.thread(self.shown.thread()?)
    }

    /// The conversation that began the one in view, where its line is.
    pub fn parent(&self) -> Option<ThreadId> {
        self.thread()?.parent_thread_id.filter(|parent| self.store.thread(*parent).is_some())
    }

    /// The project in view.
    pub fn project(&self) -> Option<ProjectId> {
        match self.shown {
            Shown::Draft(project) => Some(project),
            Shown::Unsent(draft) => draft.project,
            Shown::Thread(_) => self.thread()?.project_id,
            Shown::Nothing | Shown::Activity | Shown::Incidents | Shown::People | Shown::Settings(_) => {
                Some(self.store.projects.first()?.id)
            }
        }
    }

    /// Where a new conversation begins. The one in view may have no project.
    pub fn next(&self) -> Option<Shown> {
        let first = || Some(self.store.projects.first().filter(|_| self.shown.draft().is_none())?.id);
        Some(Shown::draft_of(self.project().or_else(first)))
    }

    /// Whether nothing of what is in view is kept.
    pub fn is_private(&self) -> bool {
        self.shown.is_private() || self.thread().is_some_and(|thread| thread.incognito)
    }

    /// Whether this is a conversation to be, in a folder of its own.
    pub fn is_apart(&self) -> bool {
        let own = |id| self.store.project(id).is_some_and(|project| project.kind == Some(ProjectKind::Drafts));
        self.shown.draft().is_some_and(|project| project.is_none_or(own))
    }
}
