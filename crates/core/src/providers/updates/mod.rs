//! Keeping the agents of this machine up to date.
//!
//! A release that Boite installed is replaced by [installing](super::installs) the next one. The person's own is
//! [updated in its place](own), so nothing of that agent may run meanwhile: prompts wait, and a turn that runs ends, or
//! stands still after its next call.

mod own;

pub use own::recover;

use super::{Provider, installs, learn, newest, reload};
use crate::{
    App,
    error::{Result, log, refuse},
    policy,
    router::Ctx,
    settings::settings,
    store::{Db, Tx},
    timers::{self, Timer},
    turns, web,
};
use anyhow::Context;
use api::{
    Refresh, ThreadId, Time,
    installs::{AgentUpdate, InstallState, Phase, ProviderParams, Route, SkipParams, UpdateState, UpdatesChanged},
    policy::Rule,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc, time::Duration};
use tokio::task::{JoinSet, spawn_blocking};

/// How long after the start the first check is, and how long one waits for a machine that is at work.
const SOON: Duration = Duration::from_secs(10 * 60);
const EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// How long an agent has to say which release is the last.
const PATIENCE: Duration = Duration::from_secs(60);

/// What is known of the updates of every agent, by its id.
const KNOWN: &str = "updates";

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Known {
    latest: Option<String>,
    checked_at: Option<Time>,
    /// The version the person does not want, or that did not start.
    skipped: Option<String>,
    failed: Option<(Phase, String)>,
    /// It was asked for, and nothing of it began yet.
    waits: bool,
    /// The updater at work, which outlives a core.
    job: Option<own::Job>,
}

/// What is being done about an agent right now.
#[derive(Clone, PartialEq)]
pub enum Doing {
    Checking,
    /// Its update waits for these conversations. It is late once their turns no longer stand still for it.
    Waiting {
        threads: Vec<ThreadId>,
        late: bool,
    },
    Updating,
}

/// Whether nothing of an agent may start.
pub fn is_held(app: &App, id: &str) -> bool {
    app.providers.doing.lock().get(id).is_some_and(|doing| *doing != Doing::Checking)
}

/// Whether the turns of an agent stand still after their next call.
pub fn pauses(app: &App, id: &str) -> bool {
    matches!(app.providers.doing.lock().get(id), Some(Doing::Waiting { late: false, .. }))
}

/// Whether nothing about any agent is in the middle. What only waits goes on with the next core.
pub fn are_done(app: &App) -> bool {
    !installs::are_at_work(app) && app.providers.doing.lock().values().all(|doing| *doing != Doing::Updating)
}

/// Starts the update of an agent, unless that is under way.
pub fn bring(app: &'static App, id: &str) -> Result<()> {
    if is_held(app, id) || installs::is_at_work(app, id) { Ok(()) } else { begin(app, &app.providers.get(id)?) }
}

pub async fn updates(ctx: Ctx, Refresh { refresh }: Refresh) -> Result<Vec<AgentUpdate>> {
    if refresh {
        check(ctx.app).await?;
    }
    ctx.app.read(|view| rows(view, ctx.app))
}

pub async fn update(ctx: Ctx, ProviderParams { provider_id }: ProviderParams) -> Result<AgentUpdate> {
    let provider = ctx.app.providers.get(&provider_id)?;
    begin(ctx.app, &provider)?;
    ctx.app.read(|view| Ok(row(ctx.app, &provider, &known(view, &provider_id)?)))
}

pub fn skip(tx: &mut Tx, SkipParams { provider_id, version }: SkipParams) -> Result<AgentUpdate> {
    let provider = tx.app.providers.get(&provider_id)?;
    let known = note(tx, &provider_id, |known| known.skipped = version)?;
    Ok(row(tx.app, &provider, &known))
}

/// Goes on with what the last core left waiting, and checks from now on. The first time is soon, whenever the last one
/// was.
pub fn start(app: &'static App) -> Result<()> {
    own::resume(app);
    app.write(|tx| {
        timers::set(tx, &Timer::Updates, tx.now + SOON)?;
        // An update that the last core did not see the end of held them.
        for provider in tx.app.providers.all() {
            if !is_held(tx.app, &provider.id) {
                turns::unpause(tx, &provider.id, turns::Update::Dropped)?;
            }
        }
        turns::begin_waiting(tx)
    })
}

/// It is time to check, unless somebody waits for this machine.
pub fn due(tx: &mut Tx) -> Result<()> {
    let schedule = turns::schedule(tx)?;
    let busy = !schedule.running.is_empty() || !schedule.queued.is_empty();
    timers::set(tx, &Timer::Updates, tx.now + if busy { SOON } else { EVERY })?;
    if !busy {
        tx.then(|app| {
            tokio::spawn(async move {
                if let Err(error) = check(app).await {
                    log!("updates of the agents: {error:?}");
                }
            });
        });
    }
    Ok(())
}

/// Finds what is newest of every agent, once for all who ask meanwhile. Then brings it, if the person wants that.
async fn check(app: &'static App) -> Result<()> {
    if policy::forbids(Rule::UpdatesAgents) {
        return Ok(());
    }
    app.providers.checks.get((), look(app)).await?;
    let (rows, automatic) = app.read(|view| Ok((rows(view, app)?, settings(view)?.auto_update_harnesses)))?;
    for row in rows.iter().filter(|row| automatic && row.pending && row.failed_phase != Some(Phase::Install)) {
        let provider = app.providers.get(&row.provider_id)?;
        if row.route == Route::Own && !app.read(|view| turns::working(view, &provider.id))?.is_empty() {
            app.write(|tx| timers::set(tx, &Timer::Updates, tx.now + SOON))?;
        } else if let Err(error) = begin(app, &provider) {
            log!("{}: {}", provider.id, error.problem().message);
        }
    }
    Ok(())
}

async fn look(app: &'static App) -> Result<()> {
    // Programs change behind the back of Boite.
    spawn_blocking(move || reload(app)).await??;
    let mut asked = app.providers.all();
    asked.retain(|provider| {
        let mut doing = app.providers.doing.lock();
        let free = route(provider).is_some() && !doing.contains_key(&provider.id);
        free && doing.insert(provider.id.clone(), Doing::Checking).is_none()
    });
    tell(app)?;
    let unsure = asked.iter().filter(|provider| provider.release.is_none() && provider.found.version.is_none());
    let unsure = unsure.filter_map(|provider| provider.asks());
    let learnt = learn(app, unsure.collect()).await;
    let found: JoinSet<_> =
        asked.iter().cloned().map(|provider| async move { (latest(app, &provider).await, provider) }).collect();
    let found = found.join_all().await;
    app.write(|tx| {
        for (latest, provider) in found {
            tx.app.providers.doing.lock().retain(|id, doing| *id != provider.id || *doing != Doing::Checking);
            let now = tx.now;
            note(tx, &provider.id, |known| {
                known.checked_at = Some(now);
                match latest {
                    Ok(latest) => {
                        if known.latest != latest || matches!(known.failed, Some((Phase::Check, _))) {
                            known.failed = None;
                        }
                        known.latest = latest;
                    }
                    Err(error) => {
                        let why = format!("Boite could not learn the last version of {}: {error:#}", provider.name);
                        known.failed = Some((Phase::Check, why));
                    }
                }
            })?;
        }
        Ok(())
    })?;
    learnt.map(drop)
}

/// The last release of an agent, `None` when nothing tells.
async fn latest(app: &App, provider: &Provider) -> anyhow::Result<Option<String>> {
    if let Some(install) = provider.profile.install.as_ref().filter(|_| provider.release.is_some()) {
        return Ok(Some(installs::last(install).await?.version));
    }
    let update = &provider.profile.update;
    if let Some(package) = &update.latest_npm {
        let address = format!("https://registry.npmjs.org/{}/latest", package.replace('/', "%2F"));
        let about: serde_json::Value = serde_json::from_str(&web::text(&address).await?)?;
        return Ok(Some(about["version"].as_str().context("the npm registry names no version")?.into()));
    }
    let (false, Some(program)) = (update.latest_args.is_empty(), &provider.found.program) else { return Ok(None) };
    let args: Vec<&str> = program.script.iter().chain(&update.latest_args).map(String::as_str).collect();
    let said = host::command(&app.dir, &program.path, &args, PATIENCE).await?;
    let about = said.stdout.find('{').zip(said.stdout.rfind('}')).map(|(start, end)| &said.stdout[start..=end]);
    let about: serde_json::Value = serde_json::from_str(about.context("it says nothing of a version")?)?;
    Ok(Some(about["latestVersion"].as_str().context("it names no version")?.into()))
}

fn begin(app: &'static App, provider: &Arc<Provider>) -> Result<()> {
    policy::check(Rule::UpdatesAgents)?;
    match route(provider) {
        Some(Route::Managed) => installs::begin(app, &provider.id).map(drop),
        Some(Route::Own) => own::begin(app, provider),
        None => {
            provider.installed()?;
            refuse!("Boite does not know how to update {}. Update it the way you installed it.", provider.name)
        }
    }
}

/// `None` for an agent there is nothing to update of.
fn route(provider: &Provider) -> Option<Route> {
    provider.installed().ok()?;
    if provider.release.is_some() {
        provider.profile.install.as_ref().map(|_| Route::Managed)
    } else {
        (!provider.profile.update.args.is_empty()).then_some(Route::Own)
    }
}

fn known(db: &Db, id: &str) -> Result<Known> {
    Ok(db.document::<BTreeMap<String, Known>>(KNOWN)?.remove(id).unwrap_or_default())
}

/// The last version its publisher named, as of the last check.
pub fn seen(db: &Db, id: &str) -> Result<Option<String>> {
    Ok(known(db, id)?.latest)
}

/// Changes what is known of an agent, and tells the clients.
fn note(tx: &mut Tx, id: &str, change: impl FnOnce(&mut Known)) -> Result<Known> {
    let mut all: BTreeMap<String, Known> = tx.document(KNOWN)?;
    let known = all.entry(id.into()).or_default();
    change(known);
    let known = known.clone();
    tx.put_document(KNOWN, &all)?;
    tx.emit(&UpdatesChanged(rows(tx, tx.app)?));
    Ok(known)
}

pub fn tell(app: &'static App) -> Result<()> {
    app.write(|tx| {
        tx.emit(&UpdatesChanged(rows(tx, tx.app)?));
        Ok(())
    })
}

pub fn rows(db: &Db, app: &App) -> Result<Vec<AgentUpdate>> {
    let known: BTreeMap<String, Known> = db.document(KNOWN)?;
    let all = app.providers.all();
    let listed = all.iter().filter(|provider| route(provider).is_some());
    let none = Known::default();
    Ok(listed.map(|provider| row(app, provider, known.get(&provider.id).unwrap_or(&none))).collect())
}

fn row(app: &App, provider: &Provider, known: &Known) -> AgentUpdate {
    let doing = app.providers.doing.lock().get(&provider.id).cloned();
    let install = installs::attempt(app, &provider.id);
    let mut waiting = None;
    let (state, failed) = match (doing, install) {
        (Some(Doing::Checking), _) => (UpdateState::Checking, None),
        (Some(Doing::Waiting { threads, .. }), _) => {
            waiting = Some(threads).filter(|threads| !threads.is_empty());
            (UpdateState::Updating, None)
        }
        (Some(Doing::Updating), _) => (UpdateState::Updating, None),
        (None, Some(InstallState::Failed { message, .. })) => (UpdateState::Failed, Some((Phase::Install, message))),
        (None, Some(_)) => (UpdateState::Updating, None),
        (None, None) if known.failed.is_some() => (UpdateState::Failed, known.failed.clone()),
        (None, None) => (UpdateState::Idle, None),
    };
    let current = provider.version().map(String::from);
    let is_newer = current.as_ref().zip(known.latest.as_ref()).is_some_and(|(has, last)| newest::is_newer(has, last));
    let rests = matches!(state, UpdateState::Idle | UpdateState::Failed);
    let (failed_phase, message) = failed.unzip();
    AgentUpdate {
        provider_id: provider.id.clone(),
        name: provider.name.clone(),
        route: route(provider).unwrap_or(Route::Own),
        current,
        latest: known.latest.clone(),
        pending: rests && is_newer && known.skipped != known.latest,
        skipped: known.skipped.clone(),
        state,
        message,
        failed_phase,
        checked_at: known.checked_at,
        waiting_for: waiting.as_ref().map(Vec::len),
        waiting_thread_ids: waiting,
    }
}
