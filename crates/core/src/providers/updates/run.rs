//! Updating an agent that the person installed, in its place: with the package manager it came from, or else with the
//! agent's own updater.
//!
//! The updater belongs to the host, so it goes on when the core restarts, and the next core sees its end.

use super::{
    Asked, Doing, KNOWN, Known, alone, apt,
    check::SOON,
    end::follow,
    is_under_way, known, note, npm,
    read::Call,
    wait::{Waits, is_same_program, until_free},
};
use crate::{
    App,
    error::{Error, Result, log, refuse},
    policy,
    providers::{
        Provider,
        find::{Program, real, unwrapped},
    },
    timers::{self, Timer},
    turns::{self, Update},
};
use api::{Time, installs::Phase, policy::Rule};
use host::{ChildId, Host, Status};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::task::spawn_blocking;

/// How long nobody may have been there for an update that a core left waiting.
const OLD: Duration = Duration::from_secs(3 * 60 * 60);

/// An updater at work, and what it was started for.
#[derive(Clone, Serialize, Deserialize)]
pub struct Job {
    pub child: ChildId,
    /// The version there was, and the one there should be. `None` when the agent would not say.
    pub before: Option<String>,
    pub latest: Option<String>,
    pub label: String,
    /// What npm replaces, when it is npm that works.
    pub package: Option<npm::Package>,
}

/// How one copy of an agent is updated.
enum Way {
    Apt(apt::Package),
    Npm(npm::Package, PathBuf),
    Alone(alone::Release),
    /// It does that itself.
    Own,
}

impl Way {
    fn of(provider: &Provider, program: &Program, latest: Option<&str>) -> Result<Self> {
        let program = unwrapped(program.shown());
        if let Some(package) = apt::Package::of(&program) {
            return Ok(Self::Apt(package));
        }
        if let Some(release) = alone::Release::of(provider, &program) {
            return Ok(Self::Alone(release));
        }
        let Some(package) = npm::Package::of(&program) else { return Ok(Self::Own) };
        package.check_place(&provider.name)?;
        // Its own updater would only look for the version again, and some give that no time.
        let is_named = latest.is_some() && provider.profile.update.latest_npm.as_ref() == Some(&package.name);
        Ok(match host::locate("npm").filter(|_| is_named) {
            Some(npm) => Self::Npm(package, npm),
            None => Self::Own,
        })
    }
}

/// How an update ended that did not fail.
enum End {
    Done,
    /// Nobody wants it any more.
    Dropped,
}

/// What a person reads of an error.
pub fn said(error: Error) -> String {
    match error {
        Error::Internal(error) => format!("{error:#}"),
        other => other.problem().message,
    }
}

pub fn begin(app: &'static App, provider: &Arc<Provider>, automatic: bool) -> Result<()> {
    let id = &provider.id;
    if is_under_way(app, id) {
        refuse!({ "providerId": id }, "{} is already updating", provider.name);
    }
    let program = real(&unwrapped(provider.installed()?.shown())).to_string_lossy().into_owned();
    app.write(|tx| {
        let waits = Waits::of(tx, id, automatic, false)?;
        waits.show(tx, id)?;
        let asked = Asked { automatic, since: tx.now, program };
        note(tx, id, |known| (known.asked, known.failed) = (Some(asked), None))
    })?;
    go(app, id.clone(), false);
    Ok(())
}

fn go(app: &'static App, id: String, held: bool) {
    tokio::spawn(async move {
        let before = app.providers.get(&id).ok().and_then(|provider| provider.version().map(String::from));
        let done = async {
            if !until_free(app, &id, held).await? {
                return Ok(End::Dropped);
            }
            log_start(app, &id);
            work(app, &id, before.clone()).await.map(|()| End::Done)
        };
        let done = done.await;
        finish(app, &id, before.as_deref(), done);
    });
}

/// Goes on with the updates that waited when the last core ended. [`recover`] held their agents.
pub fn resume(app: &'static App) {
    let doing = app.providers.doing.lock();
    let held = doing.iter().filter(|(_, doing)| **doing == Doing::Held).map(|(id, _)| id.clone());
    let held: Vec<String> = held.collect();
    drop(doing);
    for id in held {
        let waits = app.read(|view| Ok(known(view, &id)?.asked.is_some()));
        if waits.is_ok_and(|waits| waits) {
            go(app, id, true);
        }
    }
}

/// Goes on with the updaters that the last core left, and gives back the survivors that are none.
pub fn recover(app: &'static App, mut survivors: Vec<Status>) -> Result<Vec<Status>> {
    // What it waits for can take a day, and says something all along.
    let (all, heard) = app.read(|view| {
        let heard = view.one::<Option<Time>>("SELECT max(data ->> 'seen') FROM runs", [])?.flatten();
        Ok((view.document::<BTreeMap<String, Known>>(KNOWN)?, heard))
    })?;
    for (id, known) in all {
        let Some(job) = known.job else {
            if known.asked.is_some_and(|asked| Time::now() - heard.unwrap_or_default().max(asked.since) < OLD) {
                app.providers.doing.lock().insert(id, Doing::Held);
            }
            continue;
        };
        let at = survivors.iter().position(|status| status.child == job.child);
        let child = at.map(|at| app.host.adopt(job.child, 0, survivors.swap_remove(at).received));
        app.providers.doing.lock().insert(id.clone(), Doing::Held);
        tokio::spawn(async move {
            let done = follow(app, &id, &job, child).await;
            finish(app, &id, job.before.as_deref(), done.map(|()| End::Done));
        });
    }
    Ok(survivors)
}

fn finish(app: &'static App, id: &str, before: Option<&str>, done: Result<End>) {
    app.providers.doing.lock().remove(id);
    let now = app.providers.get(id).ok().and_then(|provider| provider.found.says().map(String::from));
    log_end(
        app,
        id,
        match &done {
            Ok(End::Done) => Ok("succeeded"),
            Ok(End::Dropped) => Ok("ended with state cancelled"),
            Err(error) => Err(error),
        },
    );
    let told = app.write(|tx| {
        let (update, failed) = match done {
            Ok(End::Done) => (Update::Done { from: before, to: now.as_deref() }, None),
            Ok(End::Dropped) => (Update::Dropped, None),
            Err(error) => (Update::Failed(now.as_deref()), Some((Phase::Install, said(error)))),
        };
        let (is_dropped, at) = (matches!(update, Update::Dropped), tx.now);
        let is_same = is_dropped && is_same_program(tx.app, id, &known(tx, id)?);
        note(tx, id, |known| {
            (known.asked, known.job, known.failed) = (None, None, failed);
            match () {
                () if is_same => {}
                // What was known is of another copy.
                () if is_dropped => (known.latest, known.checked_at) = (None, None),
                () => {
                    known.checked_at = Some(at);
                    // An updater that ends well has just found out itself which one is the last.
                    if known.failed.is_none() && known.latest.is_none() {
                        known.latest.clone_from(&now);
                    }
                }
            }
        })?;
        if is_dropped && !is_same {
            timers::set(tx, &Timer::Updates, tx.now + SOON)?;
        }
        turns::unpause(tx, id, update)?;
        turns::begin_waiting(tx)
    });
    if let Err(error) = told {
        log!("the update of {id}: {error:?}");
    }
    app.providers.ended.notify_waiters();
}

pub fn log_start(app: &App, id: &str) {
    let provider = app.providers.get(id).ok();
    let from = provider.as_ref().and_then(|provider| provider.version()).unwrap_or("unknown");
    log!(Info, "Updating {id} from {from}");
}

pub fn log_end(app: &App, id: &str, how: std::result::Result<&str, &Error>) {
    let provider = app.providers.get(id).ok();
    let now = provider.as_ref().and_then(|provider| provider.version()).unwrap_or("unknown");
    match how {
        Ok(how) => log!(Info, "Update of {id} {how}, now at {now}"),
        Err(Error::Internal(error)) => log!("Update of {id} failed, now at {now}: {error:#}"),
        Err(error) => log!("Update of {id} failed, now at {now}: {}", error.problem().message),
    }
}

/// Updates an agent of which nothing runs.
async fn work(app: &'static App, id: &str, before: Option<String>) -> Result<()> {
    policy::check(Rule::UpdatesAgents)?;
    let (provider, latest) = (app.providers.get(id)?, app.read(|view| known(view, id))?.latest);
    let program = provider.installed()?.clone();
    let (of, copy, last) = (provider.clone(), program.clone(), latest.clone());
    let way = spawn_blocking(move || Way::of(&of, &copy, last.as_deref())).await??;
    // Until the updater ended.
    let _alone;
    let (call, package) = match way {
        Way::Alone(release) => return release.put(app, &provider, latest).await,
        Way::Apt(package) => {
            let asked = Instant::now();
            _alone = package.alone(app).await;
            // The files that an old list names may be gone.
            package.latest(app, &provider.name, asked).await?;
            (package.upgrade(), None)
        }
        Way::Npm(package, npm) => (package.install(&npm, latest.as_deref().unwrap_or("latest")), Some(package)),
        Way::Own => (Call::own(&provider, &program, &provider.profile.update.args), None),
    };
    let job = Job { child: Host::new_child()?, before, latest, label: call.label.clone(), package };
    app.write(|tx| note(tx, id, |known| (known.asked, known.job) = (None, Some(job.clone()))))?;
    let child = app.host.spawn(job.child, call.spec(app));
    follow(app, id, &job, Some(child)).await
}
