//! What is still being tried. Each app has its own switches, and a phone may follow those of the desktop app.

use crate::{
    Caller,
    error::Result,
    router::{Ctx, Routes},
    update::VERSION,
};
use api::settings::{DesktopExperiments, Prefer, Preferences, Preferred};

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
    routes.call::<Prefer, _>(prefer);
}

/// Whether this build has a setting. Only those of an experiment may be missing.
pub fn runs(setting: &str) -> bool {
    EXPERIMENTS.iter().all(|(_, first, name)| *name != setting || build(&VERSION) >= *first)
}

/// Whether this build has an experiment.
pub fn has(id: &str) -> bool {
    EXPERIMENTS.iter().all(|(name, first, _)| *name != id || build(&VERSION) >= *first)
}

pub fn build(version: &str) -> Build {
    match version.split_once('-') {
        None => Release,
        Some((_, suffix)) if suffix.split('.').next() == Some("nightly") => Nightly,
        Some(_) => Dev,
    }
}

async fn prefer(ctx: Ctx, Preferences { experiments, language, .. }: Preferences) -> Result<Preferred> {
    let mut hub = ctx.app.hub.lock();
    if let Some(Some(origin)) = hub.origin(ctx.client) {
        origin.language = Some(language);
    }
    // A phone may say so too.
    let near = hub.desktop(ctx.client).filter(|_| ctx.caller == Caller::Owner);
    let mut desktop = ctx.app.desktop.lock();
    if let Some(near) = near
        && (near || !desktop.near)
    {
        let is_on = |id: &&str| experiments.0.iter().any(|on| on == id);
        let chosen = EXPERIMENTS.iter().map(|(id, ..)| *id).filter(is_on).map(String::from).collect();
        desktop.near = near;
        if desktop.chosen.replace(chosen) != desktop.chosen {
            let (experiments, chosen) = desktop.told().unwrap_or_default();
            hub.emit(&DesktopExperiments { experiments, chosen });
        }
    }
    let (desktop, desktop_chosen) = desktop.told().unzip();
    Ok(Preferred { ok: true, desktop, desktop_chosen })
}

impl Desktop {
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
