//! What the window opens on, as its person likes to start, and what it shows them the first time.

use super::{App, Shown};
use crate::{
    choices,
    habits::{Profile, Start},
    mochis::Here,
    panel::{Surface, Wish},
    welcome::Welcome,
};
use api::{
    ProjectId, ThreadId,
    composer::Choice,
    threads::{PermissionMode, Thread},
};
use egui::Context;
use std::mem;

/// A window that is no larger has no room for a desk beside a conversation.
const WIDE: f32 = 720.0;
const TALL: f32 = 500.0;
/// Of how many mochis it is known that their desk was opened.
const DESKS: usize = 200;

impl App {
    /// Whether it is known if somebody works here already, which is found once, when the conversations are.
    pub(super) fn settles(&mut self) -> bool {
        let known = self.store.listed && self.store.heard[2];
        if known && !self.sidebar.kept.habits.settled {
            let works = self.store.threads.iter().next().is_some() || self.sidebar.kept.toured > 0;
            self.sidebar.kept.habits.settle(works);
            self.try_out();
        }
        self.sidebar.kept.habits.settled
    }

    /// Where a new conversation starts when nothing else says: the drafts, or the project the person was in last. Before
    /// they were in any, that of the conversation where something happened last.
    pub(super) fn home(&self) -> Option<ProjectId> {
        let last = || {
            let live = || self.store.projects.iter().filter(|project| project.archived != Some(true));
            let latest = self.sidebar.kept.latest.get(&self.store.core);
            if let Some(project) = live().find(|project| Some(&project.id) == latest) {
                return Some(project.id);
            }
            let of = |thread: &Thread| live().find(|one| Some(one.id) == thread.project_id);
            let own = self.store.threads.iter().filter(|thread| !thread.archived && thread.parent_thread_id.is_none());
            let recent = own.filter(|thread| of(thread).is_some()).max_by_key(|thread| thread.updated_at);
            if let Some(project) = recent.and_then(of) {
                return Some(project.id);
            }
            let last = live().max_by_key(|project| (project.kind.is_none(), project.created_at));
            last.map(|project| project.id)
        };
        match self.sidebar.kept.habits.start {
            Start::Drafts => self.store.apart().or_else(last),
            Start::Project => last(),
        }
    }

    /// Shows the tour to a person who was never here, once they can write to an agent: before, the home says what to do.
    pub(super) fn tours(&mut self) {
        let first = self.sidebar.kept.toured == 0 && self.sidebar.kept.habits.settled;
        if first && self.welcome.is_none() && self.store.connected && choices::first(&self.store).is_some() {
            self.welcome = Some(Welcome::default());
        }
    }

    /// Has the window start as this person likes to, and a conversation that nothing was written in begin there now.
    pub(super) fn profile(&mut self, profile: Profile) {
        self.sidebar.kept.habits.choose(profile);
        if profile == Profile::Everyday {
            self.sidebar.kept.mode = Some(PermissionMode::Default);
        }
        self.try_out();
        if self.shown.draft().is_none() || !self.composer.drafts.is_vacant(self.shown) {
            return;
        }
        self.visit(self.vacant(Shown::draft_of(self.home())));
        let choice = self.composer.drafts.of(self.shown).choice.clone().or_else(|| choices::first(&self.store));
        if let Some(choice) = choice.filter(|_| profile == Profile::Everyday) {
            self.choose(Choice { permission_mode: PermissionMode::Default, ..choice });
        }
    }

    /// Opens the desk of a mochi beside its conversation, the first time that the person goes there with room for both.
    /// A panel in use keeps that for another time.
    pub(super) fn first_visit(&mut self, ctx: &Context) {
        let size = ctx.content_rect().size();
        let here = self.shown.thread().and_then(|thread| Here::of(&self.store, thread));
        let here = here.map(|here| (here.profile.id, (here.thread, size.x > WIDE && size.y > TALL)));
        let before = mem::replace(&mut self.visit, here.map(|(_, visit)| visit));
        let Some((mochi, visit)) = here.filter(|(_, visit)| Some(*visit) != before) else { return };
        let (thread, has_room) = visit;
        if !has_room || self.sidebar.kept.desks.contains(&mochi) || !self.sidebar.kept.panel.is_bare(thread) {
            return;
        }
        let desks = &mut self.sidebar.kept.desks;
        desks.push(mochi);
        desks.drain(..desks.len().saturating_sub(DESKS));
        self.grant(Wish::Show(Surface::Desk));
    }

    /// A panel that nothing was put in opens on what its person looks at first.
    pub(super) fn opening(&self, wish: Wish, thread: ThreadId) -> Wish {
        let kept = &self.sidebar.kept;
        if !matches!(wish, Wish::Toggle) || !kept.panel.is_bare(thread) || Here::of(&self.store, thread).is_some() {
            return wish;
        }
        let project = self.store.thread(thread).and_then(|thread| self.store.project(thread.project_id?));
        kept.habits.surface(project).map_or(Wish::Toggle, Wish::Show)
    }
}
