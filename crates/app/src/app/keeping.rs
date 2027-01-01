//! The apps that agents keep in the panel of a conversation: which there are, and the tabs of those that are gone.

use super::App;
use crate::{
    panel::Surface,
    store::{News, Store},
};
use api::{
    ThreadId,
    panel_apps::{Change, Changed, List, Scope, Summary},
};
use client::Told;

/// Whether the person tries them.
pub(super) fn is_on(store: &Store) -> bool {
    store.settings.get("panelApps").is_some_and(|on| on == true)
}

impl App {
    /// Asks which there are for the conversation on screen. Without the experiment they have no tab.
    pub(super) fn ask_apps(&mut self) {
        let Some(thread_id) = self.store.open.as_ref().map(|open| open.thread) else { return };
        let is_at_work = |id| self.store.project(id).is_some_and(|project| project.archived != Some(true));
        // One that is over, or whose project is, has none, and the core refuses to look. That of a mochi is in no project.
        let thread = self.store.thread(thread_id).filter(|thread| !thread.archived);
        let project = thread.filter(|thread| thread.project_id.is_none_or(is_at_work)).map(|thread| thread.project_id);
        // Those that are here stay under the pointer until the answer.
        self.store.apps.retain(|app| Some(app.project_id) == project && (app.thread_id == thread_id || app.pinned));
        if is_on(&self.store) {
            if project.is_none() {
                return;
            }
            self.link.latest::<List>(thread_id.to_string(), Scope { thread_id }, move |answer| {
                News::Apps(thread_id, answer.ok())
            });
        } else if self.store.has_settings() {
            self.store.apps.clear();
            // Another machine may have them.
            let store = &self.store;
            let is_here = |of| of == thread_id || store.thread(of).is_some();
            self.sidebar.kept.panel.close(|of, one| matches!(one, Surface::App(_)) && is_here(of));
        }
    }

    pub(super) fn kept_apps(&mut self, thread: ThreadId, apps: Vec<Summary>) {
        if self.store.open.as_ref().is_none_or(|open| open.thread != thread) {
            return;
        }
        // One may be pinned no longer.
        let is_gone = |id| apps.iter().all(|app| app.id != id);
        self.sidebar.kept.panel.close(|of, one| of == thread && matches!(one, Surface::App(id) if is_gone(*id)));
        self.store.apps = apps;
    }

    pub(super) fn app_changed(&mut self, told: &Told) {
        let Ok(changed) = told.read::<Changed>() else { return };
        if changed.change == Change::Remove {
            self.sidebar.kept.panel.close(|_, one| *one == Surface::App(changed.id));
        }
        let open = self.store.open.as_ref().and_then(|open| self.store.thread(open.thread));
        if changed.change != Change::Data && open.is_some_and(|open| open.project_id == changed.project_id) {
            self.ask_apps();
        }
    }
}
