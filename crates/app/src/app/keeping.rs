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
        let project = self.store.thread(thread_id).and_then(|thread| thread.project_id);
        // Those that are here stay under the pointer until the answer.
        self.store.apps.retain(|app| app.thread_id == thread_id || app.pinned && Some(app.project_id) == project);
        if is_on(&self.store) {
            self.link.latest::<List>(thread_id.to_string(), Scope { thread_id }, move |answer| match answer {
                Ok(apps) => News::Apps(thread_id, apps),
                Err(problem) => News::Refused(problem.message),
            });
        } else if !self.store.settings.is_empty() {
            self.store.apps.clear();
            self.sidebar.kept.panel.close(|_, one| matches!(one, Surface::App(_)));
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
        if changed.change != Change::Data && open.is_some_and(|open| open.project_id == Some(changed.project_id)) {
            self.ask_apps();
        }
    }
}
