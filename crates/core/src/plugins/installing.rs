//! An install: the program is downloaded and checked beside the version that runs, and takes its place in one go.
//!
//! It works in a task of its own, and the state of the plugin says how far it is. Until the new version is whole it can
//! be cancelled, and nothing changed. A first install that fails leaves nothing, and an update that fails leaves the
//! version that worked.

use super::{
    access, brings, choices,
    disk::{self, Coming, Installed},
    download, hold,
    hold::Act,
    pages::{self, Pages},
    pools, programs,
    programs::Part,
    recommended, runtime, shown, source, updates,
};
use crate::{
    App,
    error::{Error, Result, refuse},
    policy,
    router::Ctx,
};
use api::{
    ById,
    plugins::{InstallParams, Manifest, Plugin, Source},
    policy::Rule,
};
use serde_json::Value;
use std::time::Duration;
use tokio::{sync::watch, time::timeout};

/// How long the source of a recommended plugin may take. The newest version that is known comes otherwise.
const LOOK: Duration = Duration::from_secs(15);
/// How much of an install Bun is, when it comes along: it is most of what is downloaded.
const RUNTIME: f64 = 55.0;
/// How far it is when only the version before has to make room.
const WHOLE: f64 = 95.0;

/// What is about to be installed.
#[derive(Clone)]
pub struct Wanted {
    pub manifest: Manifest,
    /// None for a recommended one.
    pub source: Option<Source>,
    /// None when they still have to be read.
    pub pages: Option<Pages>,
}

/// An install under way.
pub struct Job {
    pub progress: f64,
    /// Set to have it give up. It has the other end for as long as it works.
    stop: watch::Sender<bool>,
}

pub async fn install(Ctx { app, .. }: Ctx, InstallParams { id, grants }: InstallParams) -> Result<Plugin> {
    policy::check(Rule::PluginsInstall)?;
    shown::known(app, &id)?;
    if shown::is_installing(app, &id) {
        return shown::state(app, &id);
    }
    let on_disk = disk::look(app, &id);
    let coming = app.plugins.lock().coming.get(&id).cloned();
    let wanted = if let Some(entry) = recommended::of(&id) {
        let installed = on_disk.installed();
        let manifest = updates::target(app, entry, installed.as_ref().map(|plugin| &plugin.manifest));
        Wanted { manifest, source: None, pages: None }
    } else if let Some(coming) = coming {
        coming
    } else {
        match on_disk {
            disk::OnDisk::Rejected(why) => {
                let again = "Remove it, then add it again from its URL.";
                let text = format!("{id} was refused ({}). {again}", why.message);
                return Err(Error::Because(text, api::to_value(&why)?));
            }
            other => match other.installed() {
                Some(Installed { manifest, source: Some(source), .. }) => {
                    Wanted { manifest, source: Some(source), pages: None }
                }
                _ => refuse!(
                    { "says": "plugin-manifest", "id": id },
                    "{id} has no manifest to reinstall from. Remove it, then add it again from its URL."
                ),
            },
        }
    };
    start(app, wanted, grants.as_ref())
}

/// Starts it and gives the state it is in then.
pub fn start(app: &'static App, wanted: Wanted, grants: Option<&Value>) -> Result<Plugin> {
    let id = wanted.manifest.id.clone();
    let held = hold::alone(app, &id, Act::Install, "installing")?;
    if wanted.manifest.executable.is_some() && brings::artifact(&wanted.manifest).is_none() {
        refuse!(
            { "says": "plugin-platform", "id": id, "platform": brings::platform() },
            "{id} has no binary for {}",
            brings::platform()
        );
    }
    let ticked = grants.map(|grants| choices::ticked(grants, &wanted.manifest)).transpose()?;
    let (stop, stopped) = watch::channel(false);
    {
        let mut state = app.plugins.lock();
        state.failures.remove(&id);
        state.jobs.insert(id.clone(), Job { progress: 0.0, stop });
    }
    shown::tell(app, &id);
    let state = shown::state(app, &id);
    host::task::spawn(async move {
        let last = disk::look(app, &id).installed();
        let is_first = last.is_none();
        let done = work(app, wanted, last, stopped.clone(), |installed, before| {
            let asked = brings::permissions(&installed.manifest).iter().copied();
            choices::change(app, &installed.manifest.id, |chosen| {
                chosen.grants = Some(match &ticked {
                    Some(ticked) => asked.filter(|one| ticked.contains(one)).collect(),
                    None => chosen.carried(before, &installed.manifest),
                });
                Ok(())
            })
        });
        let done = done.await;
        let is_done = done.as_ref().is_ok_and(|done| *done);
        // Whoever reads that it is there may use it at once: what takes time comes before, and still has it alone.
        let regranted = shown::regrant(app, &id);
        {
            let mut state = app.plugins.lock();
            state.jobs.remove(&id);
            state.pools.remove(&id);
            // One that failed stays in the list, to be tried again.
            if is_done || done.is_ok() && is_first {
                state.coming.remove(&id);
            }
            if let Err(error) = &done {
                state.failures.insert(id.clone(), error.problem().message);
            }
        }
        drop(held);
        shown::tell(app, &id);
        if let Err(error) = regranted.and_then(|()| programs::resume(app, &id, false)) {
            crate::error::log!("plugin {id}: {}", error.problem().message);
        }
        drop(stopped);
    });
    state
}

/// Says how far one is, when that is another whole percent.
fn tell(app: &'static App, id: &str, now: f64) {
    let is_new = app.plugins.lock().jobs.get_mut(id).is_some_and(|job| {
        let is_new = now.floor() > job.progress;
        job.progress = job.progress.max(now.floor());
        is_new
    });
    if is_new {
        shown::tell(app, id);
    }
}

/// Says whether it was installed, or cancelled.
async fn work(
    app: &'static App,
    wanted: Wanted,
    last: Option<Installed>,
    mut stopped: watch::Receiver<bool>,
    grant: impl Fn(&Wanted, Option<&Manifest>) -> Result<()>,
) -> Result<bool> {
    let (wanted, coming) = tokio::select! {
        brought = bring(app, wanted, last.as_ref()) => brought?,
        _ = stopped.wait_for(|stop| *stop) => return Ok(false),
    };
    let id = &wanted.manifest.id;
    // A running program cannot be replaced everywhere, and one that answers agents finishes what it was asked.
    programs::stop(app, id, Part::App).await;
    let ran = super::gateway::drain(app, id, &wanted.manifest.version).await;
    // A first one never has more than was ticked, however soon somebody looks. A later one that fails changes nothing.
    if last.is_none() {
        grant(&wanted, None)?;
    }
    let swap = coming.activate(last.as_ref())?;
    if ran && brings::has_gateway(&wanted.manifest) {
        super::gateway::replace(app, &wanted.manifest, last.as_ref(), swap).await?;
    } else {
        swap.settle();
    }
    if let Some(last) = &last {
        grant(&wanted, Some(&last.manifest))?;
    }
    Ok(true)
}

/// Brings all that the new version needs into a folder of its own.
async fn bring(app: &'static App, mut wanted: Wanted, last: Option<&Installed>) -> Result<(Wanted, Coming)> {
    let id = wanted.manifest.id.clone();
    if let Some(entry) = recommended::of(&id) {
        // On its own: whoever stops the install, or is tired of waiting, does not leave it half done.
        let _ = timeout(LOOK, host::task::spawn(updates::check(app, &entry.manifest.id))).await;
        wanted.manifest = updates::target(app, entry, last.map(|plugin| &plugin.manifest));
    }
    let manifest = &wanted.manifest;
    let artifact = brings::artifact(manifest);
    if artifact.is_none() && manifest.executable.is_some() {
        refuse!(
            {
                "says": "plugin-platform-version", "id": id, "version": manifest.version,
                "platform": brings::platform()
            },
            "{id} {} has no binary for {}",
            manifest.version, brings::platform()
        );
    }
    let pages = match (&manifest.provides.ui, wanted.pages.take()) {
        (None, _) => Pages::default(),
        (Some(_), Some(pages)) => pages,
        (Some(_), None) => pages_again(app, manifest, wanted.source.as_ref()).await?,
    };
    let coming = Coming::new(app, &id)?;
    if let (Some(artifact), Some(file)) = (artifact, brings::file(manifest)) {
        if brings::is_script(manifest) {
            runtime::bun(app, |part| tell(app, &id, part * RUNTIME)).await?;
        }
        let from = app.plugins.lock().jobs.get(&id).map_or(0.0, |job| job.progress);
        let file = coming.folder.join(file);
        download::download(&id, artifact, &file, |part| tell(app, &id, from + part * (WHOLE - from))).await?;
        host::make_program(&file)?;
    }
    let digests = pages::write(&coming.folder, pages)?;
    coming.record(manifest, wanted.source.clone(), digests)?;
    Ok((wanted, coming))
}

/// The interface of a version that is installed again, from where it was read the first time.
async fn pages_again(app: &'static App, manifest: &Manifest, from: Option<&Source>) -> Result<Pages> {
    let (id, version) = (&manifest.id, &manifest.version);
    let Some(from) = from else {
        refuse!(
            { "says": "plugin-pages", "id": id, "version": version },
            "{id} {version} provides an interface, which only a plugin added from its repository or run with boite \
             plugin dev can bring."
        );
    };
    let found = source::read(app, source::asked(&from.url, Some(&from.commit))?).await?;
    if found.source.commit != from.commit {
        refuse!("{} answered {} for {}.", from.url, found.source.commit, from.commit);
    }
    found.pages.map_err(|why| Error::Refused(why.message))
}

pub async fn cancel(Ctx { app, .. }: Ctx, ById { id }: ById) -> Result<Plugin> {
    shown::known(app, &id)?;
    let stop = app.plugins.lock().jobs.get(&id).map(|job| job.stop.clone());
    if let Some(stop) = stop {
        let _ = stop.send(true);
        stop.closed().await;
    }
    shown::state(app, &id)
}

pub async fn uninstall(Ctx { app, .. }: Ctx, ById { id }: ById) -> Result<Plugin> {
    shown::known(app, &id)?;
    let held = hold::alone(app, &id, Act::Uninstall, "uninstalling")?;
    programs::forget(app, &id).await;
    access::revoke(app, &id);
    pools::forget(app, &id);
    disk::remove(app, &id).await?;
    // Last: one that could not go keeps what its owner narrowed. Its data stays, and so does the address of its gateway.
    choices::change(app, &id, |chosen| {
        *chosen = choices::Choices { port: chosen.port, ..Default::default() };
        Ok(())
    })?;
    {
        let mut state = app.plugins.lock();
        state.coming.remove(&id);
        state.failures.remove(&id);
        state.pools.remove(&id);
    }
    drop(held);
    shown::tell(app, &id);
    shown::state(app, &id)
}
