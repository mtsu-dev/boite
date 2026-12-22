//! Installing an agent without a terminal: the release that its file names, or a later one of the same publisher.
//!
//! It is downloaded beside the releases there are, checked, unpacked, and only then used. An agent at work keeps the
//! release it was started from.

mod shelf;
mod unpack;

pub use shelf::{Release, Shelf};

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
    turns, web,
};
use api::installs::{CancelParams, InstallState, Named, Progress};
use futures_util::FutureExt;
use parking_lot::Mutex;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Read},
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{sync::Notify, task::JoinHandle, task::spawn_blocking, time::sleep};

/// How long a server may say nothing.
const SILENCE: Duration = Duration::from_secs(30);
/// How many seconds to wait before each new try of a download that broke. One that got further starts over with them.
const AGAIN: [u64; 5] = [1, 2, 4, 8, 16];
/// How often the clients hear how far a download is, at most.
const PACE: Duration = Duration::from_millis(250);
/// What has to be left of a disk once the release is on it.
const MARGIN: u64 = 256 << 20;

/// The installations at work, and those that failed until they are tried again. By the id of the agent.
pub type Attempts = Mutex<HashMap<String, Attempt>>;

pub struct Attempt {
    state: InstallState,
    /// Rung to give it up.
    stop: Arc<Notify>,
    /// `None` for whoever comes after the one who waits for it.
    work: Option<JoinHandle<()>>,
}

/// The installation at work, or the one that failed.
pub fn attempt(app: &App, id: &str) -> Option<InstallState> {
    app.providers.attempts.lock().get(id).map(|attempt| attempt.state.clone())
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
    if attempts.get(id).is_some_and(|attempt| operation(&attempt.state).is_some()) {
        refuse!("{} is being installed already.", provider.name);
    }
    let operation = String::from_utf8_lossy(&api::random::<20>("ins_")).into_owned();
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
pub async fn uninstall(ctx: Ctx, Named { provider_id: id }: Named) -> Result<InstallState> {
    let app = ctx.app;
    let provider = app.providers.get(&id)?;
    spawn_blocking(move || {
        let mut attempts = app.providers.attempts.lock();
        if attempts.get(&id).is_some_and(|attempt| operation(&attempt.state).is_some()) {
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
                        format!("{} could not be installed: {error:#}. Press Install to try again.", self.provider.name)
                    }
                    other => other.problem().message,
                };
                if let Some(attempt) = attempts.get_mut(id) {
                    attempt.state = InstallState::Failed { version: install.version, message };
                }
            }
        }
        drop(attempts);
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
            self.check_room(install, &part)?;
            tokio::select! {
                done = self.download(install, &part) => done?,
                () = self.stop.notified() => return Ok(fs::remove_file(part)?),
            }
            self.unpack(install, &part).await?;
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

    fn check_room(&self, install: &Install, part: &Path) -> Result<()> {
        let there = fs::metadata(part).map_or(0, |part| part.len());
        let unpacked: u64 = install.files.iter().map(|file| file.bytes).sum();
        let needed = (install.archive_bytes + unpacked + MARGIN).saturating_sub(there);
        match host::room(&self.app.dir) {
            Some(room) if room < needed => refuse!(
                "{} needs {} MB on this disk, and {} are free. Make some room, then press Install again.",
                self.provider.name,
                needed / 1_000_000,
                room / 1_000_000
            ),
            _ => Ok(()),
        }
    }

    async fn download(&self, install: &Install, part: &Path) -> Result<()> {
        let (name, whole) = (&self.provider.name, install.archive_bytes);
        let (mut far, mut told, mut waits) = (0, None::<Instant>, AGAIN.iter());
        loop {
            let before = far;
            let heard = |received| {
                far = received;
                if told.is_none_or(|told| told.elapsed() >= PACE) {
                    told = Some(Instant::now());
                    self.say(self.downloading(install, received));
                }
            };
            let error = match web::download(&install.url, part, whole, SILENCE, heard).await {
                Ok(()) => return Ok(()),
                Err(Error::Internal(error)) => error,
                Err(refused) => {
                    fs::remove_file(part)?;
                    let why = refused.problem().message;
                    refuse!(
                        "{name} {} cannot be downloaded: {why}. Install it yourself, or try later.",
                        install.version
                    )
                }
            };
            if far > before {
                waits = AGAIN.iter();
            }
            log!("{}: {error:#}, after {far} of {whole} bytes", self.provider.id);
            match waits.next() {
                Some(wait) => sleep(Duration::from_secs(*wait)).await,
                None => refuse!(
                    "The download of {name} stopped at {} of {} MB: {error:#}. Check the connection, then press Install \
                     to go on from there.",
                    far / 1_000_000,
                    whole / 1_000_000
                ),
            }
        }
    }

    /// Checks what was downloaded, and makes a release of it.
    async fn unpack(&self, install: &Install, part: &Path) -> Result<()> {
        let (version, operation_id) = (install.version.clone(), self.operation.clone());
        self.say(InstallState::Verifying { version: version.clone(), operation_id: operation_id.clone() });
        let file = part.to_path_buf();
        if spawn_blocking(move || digest(&file)).await?? != install.sha256.to_lowercase() {
            fs::remove_file(part)?;
            refuse!(
                "What was downloaded is not {} {version}: its digest is another one. Press Install to download it again.",
                self.provider.name
            );
        }
        self.say(InstallState::Extracting { version, operation_id });
        let (shelf, install, part) =
            (Shelf::new(&self.app.dir, &self.provider.id), install.clone(), part.to_path_buf());
        spawn_blocking(move || {
            let bench = shelf.bench()?;
            let done = unpack::unpack(&part, install.format, &install.files, &bench);
            // What cannot be unpacked now never will be.
            if part.exists() {
                fs::remove_file(part)?;
            }
            if done.is_err() {
                fs::remove_dir_all(&bench)?;
            }
            Ok(fs::rename(bench, done.map(|()| shelf.folder(&install.version))?)?)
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

fn digest(file: &Path) -> io::Result<String> {
    let (mut file, mut hash, mut block) = (File::open(file)?, Sha256::new(), vec![0; 1 << 20]);
    loop {
        match file.read(&mut block)? {
            0 => return Ok(hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect()),
            read => hash.update(&block[..read]),
        }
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
