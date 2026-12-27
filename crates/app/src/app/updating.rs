//! How the next Boite comes, on the side of the window: what is asked goes to the updater, and what it says comes back to
//! the store, which the views read.

use super::{
    App, HOME,
    wishes::{Leaving, working},
};
use crate::{
    desk::{
        Wish, diary,
        update::{Heard, Step},
    },
    texts::Text,
};
use egui::{Context, ViewportCommand, ViewportId};
use serde_json::json;

const REQUESTED: Text = Text(
    "Another machine is installing Boite {} here. Boite restarts in a moment.",
    "Une autre machine installe Boite {} ici. Boite redémarre dans un instant.",
);

// The updater speaks to the core of this computer, whatever machine is in front.
impl App {
    pub(super) fn update(&mut self, ctx: &Context, step: Step) {
        self.at(HOME, |app| app.update_own(ctx, step));
    }

    fn update_own(&mut self, ctx: &Context, step: Step) {
        let alone = self.is_away(ctx);
        if let Some(updater) = &mut self.updater {
            updater.take(step, alone, &self.link);
        }
        self.show_update();
    }

    pub(super) fn updated(&mut self, ctx: &Context, heard: Heard) {
        self.at(HOME, |app| app.own_updated(ctx, heard));
    }

    fn own_updated(&mut self, ctx: &Context, heard: Heard) {
        let Some(updater) = &mut self.updater else { return };
        if let Heard::Installed(next) = heard {
            if let Ok(mut place) = self.desk.next.lock() {
                *place = next;
            }
            self.leaving = Leaving::Sure;
            return ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
        }
        if let Heard::Wanted(version) = &heard
            && updater.state.version.as_ref() == Some(version)
        {
            // Whoever is here did not ask for it.
            self.store.problems.say(self.words.fill(REQUESTED, version));
        }
        updater.hear(heard, &self.link);
        self.show_update();
    }

    fn show_update(&mut self) {
        let now = self.updater.as_ref().map(|updater| updater.state.clone());
        let before = std::mem::replace(&mut self.store.update, now);
        if let (Some(before), Some(now)) = (before, &self.store.update)
            && before.phase != now.phase
        {
            let [from, to] = [before.phase, now.phase].map(|phase| format!("{phase:?}").to_lowercase());
            diary::note(
                &self.desk.folder,
                ("updater", "shell.update.phase"),
                &format!("the update went from {from} to {to}"),
                json!({ "phase": to, "from": from, "version": now.version, "currentVersion": now.current }),
            );
        }
    }

    /// The window is not on the screen, whoever hid it.
    fn is_away(&self, ctx: &Context) -> bool {
        self.hidden || ctx.input(|input| input.viewport().visible() == Some(false))
    }

    /// Looks again for a person who comes back. Where that is wanted, brings what is newer by itself, and installs it
    /// once nobody and nothing needs this window.
    pub(super) fn tend_update(&mut self, ctx: &Context) {
        self.at(HOME, |app| app.tend_own(ctx));
    }

    fn tend_own(&mut self, ctx: &Context) {
        if self.store.update.is_none() {
            self.show_update();
        }
        let Some(updater) = &mut self.updater else { return };
        if self.store.connected {
            updater.tell(&self.link);
        }
        if updater.is_stale() && !updater.state.is_busy() && ctx.input(|input| input.focused) {
            return self.wish(ctx, Wish::Update(Step::Look));
        }
        let wants = || self.store.settings.get("autoInstallUpdates").and_then(serde_json::Value::as_bool) == Some(true);
        let step = if updater.is_offered() {
            Step::Bring
        } else if updater.is_ready() && self.is_away(ctx) && working(&self.store) == 0 {
            Step::Alone
        } else {
            return;
        };
        if self.store.connected && wants() {
            self.wish(ctx, Wish::Update(step));
        }
    }
}
