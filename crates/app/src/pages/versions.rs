//! The version of Boite that runs and the newer one there is: what changed in it, how far bringing it is, and where to
//! get it when that fails.

use super::{policy, system};
use crate::{
    app::Order,
    form::{Form, button, button_wide},
    popover::meter,
    sheet::Look,
    texts::{CANCEL, COMES, FAILED, INSTALL_IT, LOOKS, OF_ALL, OPEN, Text},
    updates::{ALL, RESTARTS, WAITS},
};
use api::{
    Empty, Refresh, installs,
    policy::Rule,
    update::{Cancel, Channel, Get, Install, InstallParams, Phase, Status},
};

pub const SERVER: Text = Text("Server", "Serveur");
pub const LOOK: Text = Text("Check for updates", "Rechercher des mises à jour");
pub const CURRENT: Text = Text("Up to date", "À jour");
pub const AT: Text = Text("Checked at {}", "Vérifié à {}");
pub const CHANGES: Text = Text("Changelog on GitHub", "Changelog sur GitHub");
pub const BY_HAND: Text = Text("Download it manually", "Télécharger manuellement");
pub const BLOCKED: Text = Text(
    "Boite {} cannot read the data of this version yet. You will be offered the first release that can.",
    "Boite {} ne sait pas encore lire les données de cette version. La première version qui le peut vous sera proposée.",
);
pub const OFF: Text = Text(
    "App updates are turned off by your organization.",
    "Les mises à jour de l'app sont désactivées par votre organisation.",
);
pub const RELEASES: &str = "https://github.com/mtsu-dev/boite/releases";

pub fn card(form: &mut Form, status: &Status) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let is_off = policy::forbids(form.view.store, Rule::UpdatesServer);
    let looked = status.checked_at.filter(|_| !is_off).map(|at| words.fill(AT, words.clock(at)));
    let is_current = (status.phase == Phase::Current && !is_off).then(|| words.say(CURRENT).to_string());
    let under = is_current.into_iter().chain(looked).collect::<Vec<_>>().join(" · ");
    let may_look = match status.phase {
        Phase::Checking | Phase::Downloading | Phase::Waiting | Phase::Installing => false,
        Phase::Available | Phase::Error => status.version.is_none(),
        Phase::Idle | Phase::Current | Phase::Blocked => true,
    };
    if may_look && !is_off {
        let name = format!("{} {}", words.say(system::VERSION), status.current_version);
        if form.button(&name, &under, words.say(LOOK), Look::Outline) {
            form.orders.push(Order::learn::<Get>(Refresh { refresh: true }));
            form.orders.push(Order::learn::<installs::Updates>(Refresh { refresh: true }));
        }
    } else {
        form.outcome(words.say(system::VERSION), &under, (&status.current_version, theme.muted));
    }
    if is_off {
        form.part("off", true, |form| {
            form.lock(policy::lock(&form.view, &[Rule::UpdatesServer]));
            form.told(words.say(OFF), "", "", 0.0);
        });
        return;
    }
    match (status.phase, &status.version) {
        (Phase::Downloading | Phase::Waiting | Phase::Installing, _) => under_way(form, status),
        (Phase::Available | Phase::Error, Some(version)) => {
            if form.button(&words.fill(INSTALL_IT, version), "", words.say(ALL), Look::Primary) {
                form.orders.push(Order::tell::<Install>(InstallParams { version: version.clone() }));
            }
        }
        (Phase::Checking, _) => form.note(words.say(LOOKS), theme.muted),
        _ => {}
    }
    if let Some(version) = status.version.as_ref().filter(|_| status.blocked.is_some()) {
        form.note(&words.fill(BLOCKED, version), theme.muted);
    }
    if status.phase == Phase::Error {
        form.note(&status.error.as_ref().map_or(words.say(FAILED).into(), |why| words.kept(why)), theme.danger);
    }
    if let Some((name, page)) = elsewhere(status)
        && form.button(words.say(name), "", words.say(OPEN), Look::Outline)
    {
        form.orders.push(Order::Visit(page));
    }
}

/// Where to read what changed, or to get it by hand when bringing it failed.
fn elsewhere(status: &Status) -> Option<(Text, String)> {
    let failed = status.phase == Phase::Error;
    let page = match (&status.version, status.channel) {
        (Some(version), _) => format!("{RELEASES}/tag/v{version}"),
        (None, _) if !failed => return None,
        // Those of Nightly are not among the latest.
        (None, Channel::Nightly) => RELEASES.into(),
        (None, Channel::Stable) => format!("{RELEASES}/latest"),
    };
    Some((if failed { BY_HAND } else { CHANGES }, page))
}

/// How far the newer one is, which a person may still stop until it begins.
fn under_way(form: &mut Form, status: &Status) {
    let (set, words) = (form.view.set, form.view.set.words);
    let version = status.version.as_deref().unwrap_or_default();
    let name = words.fill(COMES, version);
    let comes = status.phase == Phase::Downloading;
    let had = words.weight(status.received);
    let under = match status.phase {
        Phase::Waiting => words.say(WAITS).into(),
        Phase::Installing => words.say(RESTARTS).into(),
        _ => match status.total {
            Some(all) => words.fill(OF_ALL, had).replace("{all}", &words.weight(all)),
            None => had,
        },
    };
    let title = if comes { &*name } else { version };
    if status.phase == Phase::Installing {
        form.told(title, "", &under, 0.0);
    } else {
        let does = words.say(CANCEL);
        let rect = form.told(title, "", &under, button_wide(set, does));
        if button(form.ui, set, rect, (title, does), Look::Outline) {
            form.orders.push(Order::change::<Cancel>(Empty {}));
        }
    }
    if let Some(all) = status.total.filter(|all| comes && *all > 0) {
        let place = form.more(16.0).with_max_y(form.ui.cursor().top() - 12.0);
        meter(form.ui, set.theme, place, status.received as f32 / all as f32, set.theme.accent, &name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_leads_to_the_release_that_was_found() {
        let status = |phase: &str, version: Option<&str>, channel: &str| -> Status {
            serde_json::from_value(serde_json::json!({
                "mode": "systemd", "phase": phase, "currentVersion": "1.0.0", "version": version, "channel": channel,
                "choosesChannel": true, "movedToRelease": null, "pendingMove": null, "publishedAt": null,
                "checkedAt": null, "received": 0, "total": null, "error": null,
            }))
            .expect("a status")
        };
        let page =
            |status| elsewhere(&status).map(|(name, page)| (name.0, page.trim_start_matches(RELEASES).to_string()));
        assert_eq!(page(status("available", Some("1.1.0"), "stable")), Some((CHANGES.0, "/tag/v1.1.0".into())));
        assert_eq!(page(status("error", Some("1.1.0"), "stable")), Some((BY_HAND.0, "/tag/v1.1.0".into())));
        assert_eq!(page(status("error", None, "stable")), Some((BY_HAND.0, "/latest".into())));
        assert_eq!(page(status("error", None, "nightly")), Some((BY_HAND.0, String::new())));
        assert_eq!(page(status("current", None, "stable")), None);
    }
}
