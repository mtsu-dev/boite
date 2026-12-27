//! What is still being tried. Each app has its own switches, and a phone may follow those of the desktop app.

use super::apps::{self, App};
use crate::{
    error::{Result, refuse},
    router::{Ctx, Routes, in_turn},
    update::VERSION,
};
use api::settings::{DesktopExperiments, Prefer, Preferences, Preferred};
use std::sync::Arc;

/// The builds, from the one everybody has.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub enum Build {
    Release,
    Nightly,
    Dev,
}
use Build::{Dev, Nightly, Release};

/// Each experiment, with the first build that has it, and its setting when it is of the machine and not of an app.
const EXPERIMENTS: [(&str, Build, &str); 15] = [
    ("resident-agents", Release, ""),
    ("draft-backdrop", Nightly, ""),
    ("contacts", Nightly, "contacts"),
    ("session-import", Nightly, ""),
    ("device-stream", Nightly, "deviceStream"),
    ("work-details", Nightly, ""),
    ("design", Nightly, ""),
    ("codex-computer-use", Nightly, "codexComputerUse"),
    ("raw-audio", Nightly, ""),
    ("decisions-note", Nightly, "decisionsNote"),
    ("project-categories", Nightly, ""),
    ("incidents", Nightly, "incidents"),
    ("panel-apps", Nightly, "panelApps"),
    ("remote-access", Nightly, "remoteAccess"),
    ("dexter-pointer", Dev, "dexterPointer"),
];

/// What every build has now. An app from before that still asks for them.
const FINISHED: [&str; 6] = ["whip", "debates", "theme-grain", "prompt-cache", "recording-indicators", "pinned-quotas"];

/// The desktop app that the phones follow.
#[derive(Default)]
pub struct Desktop {
    chosen: Option<Vec<String>>,
    /// It runs on this machine, and one that is elsewhere does not take its place.
    near: bool,
}

pub fn routes(routes: &mut Routes) {
    routes.call::<Prefer, _>(|ctx, said| in_turn(prefer(ctx, said)));
}

/// Whether this build has a setting. Only those of an experiment may be missing.
pub fn runs(setting: &str) -> bool {
    EXPERIMENTS.iter().all(|(_, first, name)| *name != setting || build(&VERSION) >= *first)
}

/// Whether there is such an experiment, in any build.
pub fn exists(id: &str) -> bool {
    EXPERIMENTS.iter().any(|(name, ..)| *name == id)
}

/// Those that each app switches by itself, in this build.
pub fn switches() -> impl Iterator<Item = &'static str> {
    let is_one = |(_, first, setting): &&(&str, Build, &str)| {
        *first != Release && setting.is_empty() && build(&VERSION) >= *first
    };
    EXPERIMENTS.iter().filter(is_one).map(|(id, ..)| *id)
}

/// Those that run for an app that has some on: one that everybody has does, whatever it says.
pub fn of_an_app(is_on: impl Fn(&str) -> bool) -> Vec<&'static str> {
    let runs = |(id, first, _): &&(&str, Build, &str)| *first == Release || (build(&VERSION) >= *first && is_on(id));
    EXPERIMENTS.iter().filter(runs).map(|(id, ..)| *id).collect()
}

/// Why nobody can switch an experiment here, if so.
pub fn has_no_switch(id: &str) -> Option<String> {
    match EXPERIMENTS.iter().find(|(name, ..)| *name == id)?.1 {
        Release => {
            Some(format!("experiment.{id} is no longer an experiment: it is on in every build and has no switch"))
        }
        first => is_not_in(first).map(|why| format!("experiment.{id} {why}")),
    }
}

/// Why this build does not have the experiment of a setting, if so.
pub fn lacks(setting: &str) -> Option<String> {
    let (id, first, _) = EXPERIMENTS.iter().find(|(.., name)| *name == setting)?;
    is_not_in(*first).map(|why| format!("experiment.{id} {why}"))
}

/// Which builds have what is first in one, for somebody who runs another.
fn is_not_in(first: Build) -> Option<String> {
    let own = build(&VERSION);
    let (builds, way) = match first {
        Nightly => {
            ("Nightly and Dev", "switch the update channel to Nightly in Settings > Machines and updates to try it")
        }
        Release | Dev => ("Dev", "it is still being built and no published build has it"),
    };
    let own_name = if own == Release { "a Release" } else { "a Nightly" };
    (own < first)
        .then(|| format!("runs in {builds} builds only, and this machine runs {own_name} ({}): {way}", *VERSION))
}

/// Whether this build has an experiment.
pub fn has(id: &str) -> bool {
    EXPERIMENTS.iter().all(|(name, first, _)| *name != id || build(&VERSION) >= *first)
}

/// Refuses what this build has no part of.
pub fn refuse_without(id: &str) -> Result<()> {
    match has_no_switch(id) {
        Some(why) if !has(id) => refuse!({ "feature": id }, "{why}"),
        _ => Ok(()),
    }
}

pub fn build(version: &str) -> Build {
    match version.split_once('-') {
        None => Release,
        Some((_, suffix)) if suffix.split('.').next() == Some("nightly") => Nightly,
        Some(_) => Dev,
    }
}

async fn prefer(ctx: Ctx, said: Preferences) -> Result<Preferred> {
    let app = Arc::new(App::read(&said)?);
    let (before, preferred) = {
        let mut hub = ctx.app.hub.lock();
        let from = hub.origin(ctx.client).and_then(|origin| {
            let origin = origin.as_mut()?;
            origin.language = Some(said.language);
            Some(origin.clone())
        });
        let before = ctx.app.apps.lock().hear(ctx.client, app.clone(), from, |client| hub.knows(client));
        // A phone may say that it is a desktop app too. The one of another computer comes in as a device of the owner.
        let near = hub.desktop(ctx.client).filter(|_| ctx.caller.principal() == "owner");
        let mut desktop = ctx.app.desktop.lock();
        if let Some(near) = near.filter(|near| *near || !desktop.near)
            && desktop.follow(&said, near)
        {
            let (experiments, chosen) = desktop.told().unwrap_or_default();
            hub.emit(&DesktopExperiments { experiments, chosen });
        }
        let (desktop, desktop_chosen) = desktop.told().unzip();
        (before, Preferred { ok: true, desktop, desktop_chosen })
    };
    ctx.app.write(|tx| apps::settle(tx, &app, before.as_deref()))?;
    Ok(preferred)
}

impl Desktop {
    /// Whether it chose others than those it had.
    fn follow(&mut self, said: &Preferences, near: bool) -> bool {
        let is_on = |id: &&str| said.experiments.0.iter().any(|on| on == id);
        let chosen = EXPERIMENTS.iter().map(|(id, ..)| *id).filter(is_on).map(String::from).collect();
        self.near = near;
        self.chosen.replace(chosen) != self.chosen
    }

    /// Those that run in this build, and those it chose, which a phone of another build reads its own way.
    fn told(&self) -> Option<(Vec<String>, Vec<String>)> {
        let chosen = self.chosen.as_ref()?;
        let build = build(&VERSION);
        let runs = |(id, first, _): &&(&str, Build, &str)| {
            *first == Release || build >= *first && chosen.iter().any(|chosen| chosen == id)
        };
        let finished = || FINISHED.iter().map(ToString::to_string);
        let running = EXPERIMENTS.iter().filter(runs).map(|(id, ..)| id.to_string());
        Some((running.chain(finished()).collect(), chosen.iter().cloned().chain(finished()).collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_says_which_build_it_is() {
        for (version, expected) in
            [("3.0.0", Release), ("3.0.0-nightly.12", Nightly), ("3.0.0-dev", Dev), ("3.0.0-nightlyish", Dev)]
        {
            assert!(build(version) == expected, "{version}");
        }
    }
}
