//! The desktop app of this machine brings its own releases. Its window says here how far it is, for the owner's other
//! machines, and hears from here when one of them wants the release that it offers.

use crate::{
    App, Caller,
    error::{Error, Result, log, refuse},
    hub::{ClientId, Frame, To},
    providers::updates,
    reading::{self, Misread},
    router::Ctx,
    server::machine_name,
};
use api::{
    DONE, Done, Empty,
    update::{AppChanged, AppPhase, AppStatus, AppWanted, ReportParams},
};
use parking_lot::Mutex;
use serde_json::Value;
use std::pin::pin;

/// The window that spoke last, and what it said. It leaves to install, and the core with it: what it said last stays
/// true until then, with nobody there.
#[derive(Default)]
pub struct Window(Mutex<Option<(Option<ClientId>, AppStatus)>>);

fn is_under_way(status: &AppStatus) -> bool {
    matches!(status.phase, AppPhase::Waiting | AppPhase::Installing)
}

pub async fn get(Ctx { app, .. }: Ctx, _: Empty) -> Result<Option<AppStatus>> {
    Ok(app.update.window.status())
}

pub async fn report(Ctx { app, client, caller }: Ctx, ReportParams { status }: ReportParams) -> Result<Done> {
    let window = &app.update.window;
    if caller != Caller::Owner || app.hub.lock().desktop(client) != Some(true) {
        refuse!(
            "core.desktopUpdateReport is for this machine's own desktop window only: the core token on loopback, \
             client shell"
        );
    }
    let status = read(status)?;
    let before = window.0.lock().replace((Some(client), status.clone()));
    if before.is_none_or(|(before, _)| before != Some(client)) {
        let left = app.hub.lock().departure(client);
        host::task::spawn(async move {
            left.await;
            window.left(app, client);
        });
    }
    app.hub.lock().emit(&AppChanged { status: Some(status) });
    Ok(DONE)
}

fn read(status: Value) -> Result<AppStatus> {
    const PHASES: &str = "idle, checking, current, available, downloading, ready, waiting, installing, error";
    let phase = status["phase"].as_str().unwrap_or_default();
    let wrong = |what: String| Error::Invalid(format!("core.desktopUpdateReport.status{what}"));
    if !PHASES.split(", ").any(|one| one == phase) {
        return Err(wrong(format!(".phase must be one of {PHASES}")));
    }
    let short = |name: &str, most| status[name].as_str().is_none_or(|text| text.chars().count() <= most);
    if let Some((name, most)) =
        [("currentVersion", 80), ("version", 80), ("error", 2000)].into_iter().find(|(name, most)| !short(name, *most))
    {
        return Err(wrong(format!(".{name} must be a string of at most {most} characters")));
    }
    reading::read_value(&status.to_string()).map_err(|Misread { path, reason }| wrong(format!(".{path}: {reason}")))
}

impl Window {
    pub fn status(&self) -> Option<AppStatus> {
        self.0.lock().as_ref().map(|(_, status)| status.clone())
    }

    fn left(&self, app: &App, client: ClientId) {
        let mut said = self.0.lock();
        match &mut *said {
            Some((who, status)) if *who == Some(client) && is_under_way(status) => *who = None,
            Some((who, _)) if *who == Some(client) => {
                *said = None;
                drop(said);
                app.hub.lock().emit(&AppChanged { status: None });
            }
            _ => {}
        }
    }

    /// Why it cannot install `version` now.
    pub fn refusal(&self, version: &str) -> Option<String> {
        self.ready(version).err()
    }

    /// Whom to ask for it, or nobody when that is under way.
    fn ready(&self, version: &str) -> Result<Option<ClientId>, String> {
        let machine = machine_name();
        let said = self.0.lock();
        let is_this = |status: &AppStatus| status.version.as_deref() == Some(version);
        match &*said {
            Some((_, status)) if is_under_way(status) && is_this(status) => Ok(None),
            None | Some((None, _)) => Err(format!("Boite is not open on {machine}")),
            Some((_, status)) if !is_this(status) => {
                let offered = status.version.as_deref().unwrap_or("no release");
                Err(format!("The desktop app on {machine} offers {offered}, not {version}"))
            }
            Some((client, AppStatus { phase, .. })) => match phase {
                AppPhase::Available | AppPhase::Downloading | AppPhase::Ready | AppPhase::Error => Ok(*client),
                phase => Err(format!(
                    "The desktop app on {machine} cannot install now ({})",
                    format!("{phase:?}").to_lowercase()
                )),
            },
        }
    }
}

/// Asks the window for `version`, once no agent is in the middle of its own update: the core ends with that.
pub async fn ask(app: &'static App, version: String) {
    loop {
        let mut ended = pin!(app.providers.ended.notified());
        ended.as_mut().enable();
        if updates::are_done(app) {
            break;
        }
        ended.await;
    }
    match app.update.window.ready(&version) {
        Ok(Some(client)) => app.hub.lock().send(To::Client(client), Frame::event(&AppWanted { version })),
        Ok(None) => {}
        Err(why) => log!("the desktop app was not asked for {version}: {why}"),
    }
}
