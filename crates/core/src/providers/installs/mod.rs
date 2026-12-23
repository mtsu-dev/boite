//! Installing an agent without a terminal: the release that its file names, or a later one of the same publisher.
//!
//! It is downloaded beside the releases there are, checked, unpacked, and only then used. An agent at work keeps the
//! release it was started from.

pub mod bring;
mod shelf;
mod unpack;

pub use shelf::{Release, Shelf};
pub use unpack::{names, read as unzip, unpack};

use super::{
    Provider,
    file::{Install, is_plain},
    newest, reload, updates,
};
use crate::{
    App,
    error::{Error, Result, log, refuse},
    router::Ctx,
    store::Db,
    token, turns, web,
};
use api::installs::{CancelParams, InstallState, Progress, ProviderParams};
use futures_util::FutureExt;
use parking_lot::Mutex;
use std::{collections::HashMap, fs, sync::Arc};
use tokio::{
    sync::Notify,
    task::{JoinHandle, spawn_blocking},
};

/// The installations at work, and those that failed until they are tried again. By the id of the agent.
pub type Attempts = Mutex<HashMap<String, Attempt>>;

pub struct Attempt {
    state: InstallState,
    /// Rung to give it up.
    stop: Arc<Notify>,
    /// `None` for whoever comes after the one who waits for it.
    work: Option<JoinHandle<()>>,
}

impl Attempt {
    fn is_at_work(&self) -> bool {
        operation(&self.state).is_some()
    }
}

/// The installation at work, or the one that failed.
pub fn attempt(app: &App, id: &str) -> Option<InstallState> {
    app.providers.attempts.lock().get(id).map(|attempt| attempt.state.clone())
}

pub fn is_at_work(app: &App, id: &str) -> bool {
    app.providers.attempts.lock().get(id).is_some_and(Attempt::is_at_work)
}

pub fn are_at_work(app: &App) -> bool {
    app.providers.attempts.lock().values().any(Attempt::is_at_work)
}

/// `None` for an agent Boite has no release of.
pub fn state(db: &Db, app: &App, provider: &Provider) -> Result<Option<InstallState>> {
    let Some(install) = &provider.profile.install else { return Ok(None) };
    if let Some(state) = attempt(app, &provider.id) {
        return Ok(Some(state));
    }
    let pinned = install.version.clone();
    Ok(Some(match provider.release.clone() {
        Some(Release { version, installed_at }) => {
            let known = [Some(pinned), updates::seen(db, &provider.id)?].into_iter().flatten();
            let newer = known.filter(|known| newest::is_newer(&version, known));
            let available = newer.max_by(|one, other| newest::compare(one, other)).unwrap_or(version.clone());
            InstallState::Installed { version, installed_at, available }
        }
        None => InstallState::Absent { version: pinned, archive_bytes: install.archive_bytes },
    }))
}

fn stands(app: &'static App, id: &str) -> Result<InstallState> {
    let provider = app.providers.get(id)?;
    let state = app.read(|view| state(view, app, &provider))?;
    state.ok_or_else(|| Error::Refused(format!("Boite has no release of {} for this machine.", provider.name)))
}

/// Starts installing, and answers with where that is. The rest is told as it happens.
pub fn begin(app: &'static App, id: &str) -> Result<InstallState> {
    let provider = app.providers.get(id)?;
    provider.allowed()?;
    let Some(install) = provider.profile.install.clone() else {
        refuse!(
            "Boite has no release of {} for this machine. Install it yourself, then refresh this list.",
            provider.name
        )
    };
    let mut attempts = app.providers.attempts.lock();
    if attempts.get(id).is_some_and(Attempt::is_at_work) {
        refuse!("{} is being installed already.", provider.name);
    }
    let operation = token::id::<20>("ins_");
    let attempt = Installing { app, provider, operation, stop: Arc::default() };
    let state = attempt.downloading(&install, 0);
    let (stop, work) = (attempt.stop.clone(), tokio::spawn(attempt.run(install)));
    attempts.insert(id.into(), Attempt { state: state.clone(), stop, work: Some(work) });
    drop(attempts);
    updates::tell(app)?;
    Ok(state)
}

/// Answers once nothing is done about it any more.
pub async fn cancel(ctx: Ctx, CancelParams { provider_id: id, operation_id }: CancelParams) -> Result<InstallState> {
    let work = ctx.app.providers.attempts.lock().get_mut(&id).and_then(|attempt| {
        let known = operation(&attempt.state) == Some(&operation_id);
        known.then(|| attempt.stop.notify_one());
        attempt.work.take_if(|_| known)
    });
    if let Some(work) = work {
        work.await?;
    }
    stands(ctx.app, &id)
}

fn operation(state: &InstallState) -> Option<&String> {
    match state {
        InstallState::Downloading { operation_id, .. }
        | InstallState::Verifying { operation_id, .. }
        | InstallState::Extracting { operation_id, .. } => Some(operation_id),
        InstallState::Absent { .. } | InstallState::Installed { .. } | InstallState::Failed { .. } => None,
    }
}

/// Its conversations go on with the release until they are over, and it is deleted after that.
pub async fn uninstall(ctx: Ctx, ProviderParams { provider_id: id }: ProviderParams) -> Result<InstallState> {
    let app = ctx.app;
    let provider = app.providers.get(&id)?;
    spawn_blocking(move || {
        let mut attempts = app.providers.attempts.lock();
        if attempts.get(&id).is_some_and(Attempt::is_at_work) {
            refuse!("{} is being installed. Cancel that first.", provider.name);
        }
        attempts.remove(&id);
        drop(attempts);
        if provider.release.is_some() {
            Shelf::new(&app.dir, &id).put_away()?;
        }
        reload(app)?;
        clear(app, &id)?;
        let state = stands(app, &id)?;
        app.hub.lock().emit(&Progress { provider_id: id, state: state.clone() });
        updates::tell(app)?;
        Ok(state)
    })
    .await?
}

/// Deletes the releases of an agent that nothing uses.
pub fn clear(app: &'static App, id: &str) -> Result<()> {
    let at_work = app.read(|view| turns::programs(view))?;
    Shelf::new(&app.dir, id).clear(&at_work);
    Ok(())
}

/// One installation at work.
struct Installing {
    app: &'static App,
    provider: Arc<Provider>,
    operation: String,
    stop: Arc<Notify>,
}

impl Installing {
    async fn run(self, pinned: Install) {
        let install = last(&pinned).await.unwrap_or_else(|error| {
            log!("{}: {error:?}", self.provider.id);
            pinned
        });
        let done = self.bring(&install).await;
        let (app, id) = (self.app, &self.provider.id);
        let mut attempts = app.providers.attempts.lock();
        match done {
            Ok(()) => drop(attempts.remove(id)),
            Err(error) => {
                let message = match error {
                    Error::Internal(error) => {
                        format!("{} could not be installed: {error:#}. Try again.", self.provider.name)
                    }
                    other => other.problem().message,
                };
                if let Some(attempt) = attempts.get_mut(id) {
                    attempt.state = InstallState::Failed { version: install.version, message };
                }
            }
        }
        drop(attempts);
        app.providers.ended.notify_waiters();
        match stands(app, id).and_then(|state| updates::tell(app).map(|()| state)) {
            Ok(state) => self.say(state),
            Err(error) => log!("{id}: {error:?}"),
        }
    }

    /// Everything from the download to the first use. Being stopped is no failure.
    async fn bring(&self, install: &Install) -> Result<()> {
        let (app, provider) = (self.app, &self.provider);
        if provider.release.as_ref().is_some_and(|used| !newest::is_newer(&used.version, &install.version)) {
            return Ok(());
        }
        let shelf = Shelf::new(&app.dir, &provider.id);
        if !shelf.folder(&install.version).is_dir() {
            let part = shelf.part(&install.sha256)?;
            bring::check_room(&provider.name, install, &part)?;
            let heard = |received| self.say(self.downloading(install, received));
            tokio::select! {
                done = bring::download(&provider.name, install, &part, heard) => done?,
                () = self.stop.notified() => return Ok(fs::remove_file(part)?),
            }
            let (version, operation_id) = (install.version.clone(), self.operation.clone());
            self.say(InstallState::Verifying { version: version.clone(), operation_id: operation_id.clone() });
            bring::check(&provider.name, install, &part).await?;
            self.say(InstallState::Extracting { version, operation_id });
            bring::shelve(Shelf::new(&app.dir, &provider.id), install.clone(), &part).await?;
        }
        let stopped = self.stop.notified().now_or_never().is_some();
        let (id, version) = (provider.id.clone(), install.version.clone());
        spawn_blocking(move || {
            if !stopped {
                shelf.put_in_use(&version)?;
                reload(app)?;
            }
            clear(app, &id)
        })
        .await?
    }

    fn downloading(&self, install: &Install, received_bytes: u64) -> InstallState {
        InstallState::Downloading {
            version: install.version.clone(),
            received_bytes,
            total_bytes: install.archive_bytes,
            operation_id: self.operation.clone(),
        }
    }

    fn say(&self, state: InstallState) {
        let id = &self.provider.id;
        if let Some(attempt) = self.app.providers.attempts.lock().get_mut(id) {
            attempt.state = state.clone();
        }
        self.app.hub.lock().emit(&Progress { provider_id: id.clone(), state });
    }
}

/// The last release of its publisher, or the one Boite was shipped with where nobody says which is the last.
pub async fn last(pinned: &Install) -> anyhow::Result<Install> {
    let Some(latest) = &pinned.latest else { return Ok(pinned.clone()) };
    let version = web::text(&latest.version_url).await?;
    let version = version.trim();
    anyhow::ensure!(is_plain(version), "{version:.80} is no version");
    let manifest = web::text(&latest.manifest.replace("{version}", version)).await?;
    let found = newest::published(pinned, version, &manifest)?;
    Ok(if newest::is_newer(&pinned.version, &found.version) { found } else { pinned.clone() })
}
