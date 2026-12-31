//! How the next Boite comes, on the side of the window: what is asked goes to the updater, and what it says comes back to
//! the store, which the views read.

use super::{
    App, HOME,
    hub::Side,
    wishes::{Leaving, working},
};
use crate::{
    desk::{
        Wish, diary,
        update::{Heard, Phase, Step, Why},
    },
    link::Link,
    store::Store,
    texts::Text,
    updates::look,
};
use egui::{Context, ViewportCommand, ViewportId};
use serde_json::json;

const REQUESTED: Text = Text(
    "Another machine is installing Boite {} here. Boite restarts in a moment.",
    "Une autre machine installe Boite {} ici. Boite redémarre dans un instant.",
);

/// Has a machine that is there look, when nobody did for a while.
pub(super) fn looks(link: &Link, store: &mut Store) {
    if store.connected {
        look::again(store).iter().for_each(|ask| ask.run(link));
    }
}

// The updater speaks to the core of this computer, whatever machine is in front.
impl App {
    pub(super) fn update(&mut self, ctx: &Context, step: Step) {
        self.at(HOME, |app| app.update_own(ctx, step));
    }

    fn update_own(&mut self, ctx: &Context, step: Step) {
        let alone = self.is_away(ctx);
        let Some(updater) = &mut self.updater else { return };
        let before = updater.state.why.clone();
        updater.take(step, alone, &self.link);
        let failed = updater.state.why.clone().filter(|why| before.as_ref() != Some(why));
        self.show_update(failed);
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
        let failed = heard.failed().cloned();
        updater.hear(heard, &self.link);
        self.show_update(failed);
    }

    /// Has the views see how far it is, and writes that down, with why it `failed`.
    fn show_update(&mut self, failed: Option<Why>) {
        let Some(now) = self.updater.as_ref().map(|updater| updater.state.clone()) else { return };
        let before = self.store.update.replace(now.clone()).map(|before| before.phase);
        let name = |phase: Phase| format!("{phase:?}").to_lowercase();
        // What went wrong before this start is that the installer did not do its work.
        let (from, failed) = before.map_or((name(Phase::Installing), now.why), |from| (name(from), failed));
        let (version, current) = (&now.version, &now.current);
        let about = |phase| json!({ "phase": phase, "from": from, "version": version, "currentVersion": current });
        if let Some(why) = failed {
            let message = format!("the app update failed while {from}: {why}");
            diary::fault(&self.desk.folder, ("updater", "shell.update.failed"), &message, about(&from));
        }
        if before.is_some_and(|before| before != now.phase) && now.phase != Phase::Failed {
            let to = name(now.phase);
            let message = format!("the update went from {from} to {to}");
            diary::note(&self.desk.folder, ("updater", "shell.update.phase"), &message, about(&to));
        }
    }

    /// The window is not on the screen, whoever hid it.
    fn is_away(&self, ctx: &Context) -> bool {
        self.hidden || ctx.input(|input| input.viewport().visible() == Some(false))
    }

    /// Has every machine look again for a person who comes back. Where that is wanted, brings what is newer by itself, and installs it
    /// once nobody and nothing needs this window.
    pub(super) fn tend_update(&mut self, ctx: &Context) {
        self.at(HOME, |app| app.tend_own(ctx));
        if ctx.input(|input| input.focused) {
            looks(&self.link, &mut self.store);
            self.hub.sides.iter_mut().for_each(Side::looks);
        }
    }

    fn tend_own(&mut self, ctx: &Context) {
        if self.store.update.is_none() {
            self.show_update(None);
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
