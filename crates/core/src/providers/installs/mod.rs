//! Installing an agent without a terminal: the release that its file names, or a later one of the same publisher.
//!
//! It is downloaded beside the releases there are, checked, unpacked, and only then used. An agent at work keeps the
//! release it was started from.

pub mod bring;
mod clear;
mod offer;
mod shelf;
mod unpack;

pub use clear::{clear, settle, tidy, uninstall};
pub use offer::{FRESH, Offers, fresh, is_current, offer, refresh};
pub use shelf::remove;
pub use shelf::{Release, Shelf};
pub use unpack::{names, unpack, unpack_one, unzip};

use super::{Provider, file::Install, file::is_plain, reload, updates};
use crate::{
    App,
    error::{Error, Result, log, refuse},
    router::Ctx,
    token,
};
use api::installs::{CancelParams, InstallState, Progress, ProviderParams};
use futures_util::FutureExt;
use host::task::spawn_blocking;
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    mem::discriminant,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};
use tokio::sync::{Notify, watch};

/// The installations at work, and those that failed until they are tried again. By the id of the agent.
pub type Attempts = Mutex<HashMap<String, Attempt>>;

pub struct Attempt {
    state: InstallState,
    since: Instant,
    /// Rung to give it up.
    stop: Arc<Notify>,
    /// How it ended, for whoever waits for that.
    ended: watch::Sender<Option<Outcome>>,
}

#[derive(Clone, Debug)]
pub enum Outcome {
    Installed,
    Cancelled,
    /// Why.
    Failed(String),
}

/// The installation of an agent that is at work, by its id.
fn operation(attempts: &HashMap<String, Attempt>, id: &str) -> Option<String> {
    match &attempts.get(id)?.state {
        InstallState::Downloading { operation_id, .. }
        | InstallState::Verifying { operation_id, .. }
        | InstallState::Extracting { operation_id, .. } => Some(operation_id.clone()),
        InstallState::Absent { .. } | InstallState::Installed { .. } | InstallState::Failed { .. } => None,
    }
}

pub fn is_at_work(app: &App, id: &str) -> bool {
    operation(&app.providers.attempts.lock(), id).is_some()
}

pub fn are_at_work(app: &App) -> bool {
    let attempts = app.providers.attempts.lock();
    attempts.keys().any(|id| operation(&attempts, id).is_some())
}

/// How the installation at work ends. `None` when there is none.
pub async fn end(app: &App, id: &str) -> Option<Outcome> {
    let mut ended = {
        let attempts = app.providers.attempts.lock();
        operation(&attempts, id)?;
        attempts.get(id)?.ended.subscribe()
    };
    ended.wait_for(Option::is_some).await.ok()?.clone()
}

/// `None` for an agent Boite has no release of.
pub fn state(app: &App, provider: &Provider) -> Option<InstallState> {
    let install = offer(app, provider)?;
    let failed = |message: String| Some(InstallState::Failed { version: install.version.clone(), message });
    if let Err(error) = check_processor(&provider.id, &install) {
        return failed(error.problem().message);
    }
    let attempts = app.providers.attempts.lock();
    if let Some(Attempt { state, .. }) = attempts.get(&provider.id) {
        // A failure says nothing of the release that came after it.
        if !matches!(state, InstallState::Failed { version, .. } if *version != install.version) {
            return Some(state.clone());
        }
    }
    drop(attempts);
    match &provider.release {
        Err(why) => failed(why.clone()),
        Ok(None) => Some(InstallState::Absent { version: install.version, archive_bytes: install.archive_bytes }),
        Ok(Some(Release { version, installed_at, .. })) => {
            let available = if is_current(version, &install) { version.clone() } else { install.version };
            Some(InstallState::Installed { version: version.clone(), installed_at: *installed_at, available })
        }
    }
}

fn check_processor(id: &str, install: &Install) -> Result<()> {
    let here = Install::processor();
    match &install.arch {
        Some(arch) if arch != here => refuse!(
            { "providerId": id, "expectedArch": arch, "actualArch": here },
            "{id} requires {arch}; this machine is {here}"
        ),
        _ => Ok(()),
    }
}

/// Starts installing, and answers with where that is. The rest is told as it happens.
pub async fn install(ctx: Ctx, ProviderParams { provider_id }: ProviderParams) -> Result<InstallState> {
    let provider = ctx.app.providers.get(&provider_id)?;
    provider.allowed()?;
    match fresh(ctx.app, &provider, FRESH).await {
        Some(install) => begin(ctx.app, &provider, install),
        None => refuse!(
            { "providerId": provider_id },
            "{provider_id} has nothing for Boite to install on this platform"
        ),
    }
}

pub fn begin(app: &'static App, provider: &Arc<Provider>, install: Install) -> Result<InstallState> {
    let id = &provider.id;
    check_processor(id, &install)?;
    let mut attempts = app.providers.attempts.lock();
    if let Some(operation) = operation(&attempts, id) {
        refuse!({ "providerId": id, "operationId": operation }, "an install of {id} is already running");
    }
    // Its folder may be on its way out, with all that would come into it.
    if updates::is_held(app, id) {
        refuse!({ "providerId": id }, "{} is being updated or removed", provider.name);
    }
    let shelf = Shelf::new(&app.dir, id);
    if !is_plain(&install.version) {
        let (name, folder) = (&install.version, shelf.releases().display().to_string());
        refuse!(
            { "name": name, "dir": folder },
            "the release version {name} is not a plain directory name under {folder}"
        );
    }
    if let Some((used, _)) = shelf.in_use()?.filter(|(used, _)| is_current(&used.version, &install)) {
        refuse!({ "providerId": id, "version": used.version }, "{id} is up to date on {}", used.version);
    }
    let part = shelf.part(&install)?;
    bring::check_room(id, &install, &part)?;

    let operation = token::id::<20>("inst_");
    let attempt = Installing { app, provider: provider.clone(), operation, stop: Arc::default() };
    let (state, since, stop) = (attempt.downloading(&install, 0), Instant::now(), attempt.stop.clone());
    attempts.insert(id.clone(), Attempt { state: state.clone(), since, stop, ended: watch::Sender::default() });
    drop(attempts);
    let megabytes = (install.archive_bytes + (1 << 19)) >> 20;
    log!(Info, "Installing {id} {}: downloading {megabytes} MiB", install.version);
    app.hub.lock().emit(&Progress { provider_id: id.clone(), state: state.clone() });
    host::task::spawn(attempt.run(install, part));
    updates::tell(app)?;
    Ok(state)
}

/// Answers with where it was. That it was given up is told once it is.
pub fn cancel(app: &App, CancelParams { provider_id: id, operation_id }: &CancelParams) -> Result<InstallState> {
    let attempts = app.providers.attempts.lock();
    let Some(running) = operation(&attempts, id) else {
        refuse!({ "providerId": id }, "no install of {id} is running")
    };
    if running != *operation_id {
        refuse!(
            { "providerId": id, "operationId": operation_id, "runningOperationId": running },
            "that operation is not the one running"
        );
    }
    let attempt = &attempts[id];
    attempt.stop.notify_one();
    Ok(attempt.state.clone())
}

/// One installation at work.
struct Installing {
    app: &'static App,
    provider: Arc<Provider>,
    operation: String,
    stop: Arc<Notify>,
}

impl Installing {
    async fn run(self, install: Install, part: PathBuf) {
        let (id, version) = (&self.provider.id, &install.version);
        let outcome = match self.bring(&install, &part).await {
            Ok(true) => Outcome::Installed,
            Ok(false) => Outcome::Cancelled,
            Err(Error::Internal(error)) => Outcome::Failed(format!("{error:#}")),
            Err(error) => Outcome::Failed(error.problem().message),
        };
        if let Err(error) = self.leave(&install, &part, &outcome) {
            log!("{id} {version}: what is left of it stays: {error:?}");
        }
        let mut attempts = self.app.providers.attempts.lock();
        let attempt = attempts.remove(id).expect("it was put there when this began");
        let (since, seconds) = (attempt.since, attempt.since.elapsed().as_secs_f64().round());
        match &outcome {
            Outcome::Installed => log!(Info, "Installing {id} {version}: installed"),
            Outcome::Cancelled => log!(Info, "Installing {id} {version} was cancelled"),
            Outcome::Failed(message) => {
                log!("Installing {id} {version} failed after {seconds} s: {message}");
                let state = InstallState::Failed { version: version.clone(), message: message.clone() };
                let failed = Attempt { state, since, stop: Arc::default(), ended: watch::Sender::default() };
                attempts.insert(id.clone(), failed);
            }
        }
        drop(attempts);
        // Its file may be gone by now.
        let provider = self.app.providers.get(id).unwrap_or(self.provider);
        if let Some(state) = state(self.app, &provider) {
            self.app.hub.lock().emit(&Progress { provider_id: provider.id.clone(), state });
        }
        let is_in_use = matches!(outcome, Outcome::Installed);
        attempt.ended.send_replace(Some(outcome));
        self.app.providers.ended.notify_waiters();
        let told = if is_in_use { updates::landed(self.app, &provider.id) } else { updates::tell(self.app) };
        if let Err(error) = told {
            log!("{}: {error:?}", provider.id);
        }
    }

    /// Everything from the download to the first use. `false` when it was given up.
    async fn bring(&self, install: &Install, part: &Path) -> Result<bool> {
        let (app, id) = (self.app, &self.provider.id);
        let (version, operation_id) = (install.version.clone(), self.operation.clone());
        let fetched = async {
            bring::download(id, install, part, |received| self.say(self.downloading(install, received))).await?;
            self.say(InstallState::Verifying { version: version.clone(), operation_id: operation_id.clone() });
            bring::check(install, part).await
        };
        tokio::select! {
            fetched = fetched => fetched?,
            () = self.stop.notified() => return Ok(false),
        }
        self.say(InstallState::Extracting { version: version.clone(), operation_id });
        let shelf = Shelf::new(&app.dir, id);
        if shelf.leads_away() {
            refuse!("the release directory is a symlink");
        }
        bring::shelve(Shelf::new(&app.dir, id), install.clone(), part).await?;
        if self.stop.notified().now_or_never().is_some() {
            return Ok(false);
        }
        let install = install.clone();
        spawn_blocking(move || {
            shelf.put_in_use(&install)?;
            reload(app).map(drop)
        })
        .await??;
        Ok(true)
    }

    /// Clears what nobody goes on with. The release that was replaced stays while something runs from it.
    fn leave(&self, install: &Install, part: &Path, outcome: &Outcome) -> Result<()> {
        let shelf = Shelf::new(&self.app.dir, &self.provider.id);
        match outcome {
            Outcome::Installed => {
                clear(self.app, &self.provider.id)?;
                shelf.clear_downloads(None);
            }
            Outcome::Cancelled => shelf::drop_part(part)?,
            Outcome::Failed(_) => {}
        }
        let is_used = shelf.in_use().is_ok_and(|used| used.is_some_and(|(used, _)| used.version == install.version));
        if !is_used && !shelf.leads_away() {
            remove(&shelf.folder(&install.version))?;
        }
        Ok(())
    }

    fn downloading(&self, install: &Install, received_bytes: u64) -> InstallState {
        InstallState::Downloading {
            version: install.version.clone(),
            received_bytes,
            total_bytes: install.archive_bytes,
            operation_id: self.operation.clone(),
        }
    }

    /// Where it is now, for the clients. The log has each step once.
    fn say(&self, state: InstallState) {
        let id = &self.provider.id;
        if let Some(attempt) = self.app.providers.attempts.lock().get_mut(id) {
            let is_next = discriminant(&attempt.state) != discriminant(&state);
            match &state {
                InstallState::Verifying { version, .. } if is_next => {
                    log!(Info, "Installing {id} {version}: verifying")
                }
                InstallState::Extracting { version, .. } if is_next => {
                    log!(Info, "Installing {id} {version}: extracting");
                }
                _ => {}
            }
            attempt.state = state.clone();
        }
        self.app.hub.lock().emit(&Progress { provider_id: id.clone(), state });
    }
}
