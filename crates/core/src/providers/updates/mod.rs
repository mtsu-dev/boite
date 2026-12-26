//! Keeping the agents of this machine up to date.
//!
//! A release that Boite installed is replaced by [installing](super::installs) the next one, and the agents at work keep
//! theirs. The person's own is [updated in its place](run), so nothing of that agent may run meanwhile: a turn that runs
//! ends, or stands still after its next call, and prompts wait until it is done.

mod alone;
mod apt;
mod check;
mod end;
mod npm;
mod ours;
mod read;
mod run;
mod wait;
mod words;

use check::look;
pub use check::{due, start};
pub use run::recover;

use super::{Provider, installs, newest};
use crate::{
    App,
    error::{Error, Result, refuse},
    order, policy,
    router::Ctx,
    store::{Db, Tx},
};
use api::{
    Refresh, ThreadId, Time,
    installs::{AgentUpdate, Phase, ProviderParams, Route, SkipParams, UpdateState, UpdatesChanged},
    policy::Rule,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

/// Whether the package manager of a phone brought a program.
pub fn is_of_apt(program: &str) -> bool {
    apt::Package::of(program).is_some()
}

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
    asked: Option<Asked>,
    /// The updater at work, which outlives a core.
    job: Option<run::Job>,
}

/// An update that waits for its agents.
#[derive(Clone, Serialize, Deserialize)]
struct Asked {
    /// Nobody asked: it is one that the person wants done by itself.
    automatic: bool,
    since: Time,
    /// What would be replaced.
    program: String,
}

/// What is being done about an agent right now.
#[derive(Clone, PartialEq)]
pub enum Doing {
    Checking,
    /// Its update waits for these conversations. Their turns stand still for it after their next call, or not.
    Waiting {
        threads: Vec<ThreadId>,
        pauses: bool,
    },
    /// Boite brings its next release.
    Bringing,
    /// Its program is being replaced or taken away, so nothing starts it.
    Held,
}

/// Whether nothing of an agent may start.
pub fn is_held(app: &App, id: &str) -> bool {
    app.providers.doing.lock().get(id) == Some(&Doing::Held)
}

/// Whether the turns of an agent stand still after their next call.
pub fn pauses(app: &App, id: &str) -> bool {
    matches!(app.providers.doing.lock().get(id), Some(Doing::Waiting { pauses: true, .. }))
}

/// Whether the turns that stand still for an agent have something to wait for.
pub fn is_under_way(app: &App, id: &str) -> bool {
    app.providers.doing.lock().get(id).is_some_and(|doing| *doing != Doing::Checking)
}

/// Whether nothing about any agent is in the middle. What only waits goes on with the next core.
pub fn are_done(app: &App) -> bool {
    let is_waiting = |doing: &Doing| matches!(doing, Doing::Checking | Doing::Waiting { .. });
    !installs::are_at_work(app) && app.providers.doing.lock().values().all(is_waiting)
}

/// Has nothing start an agent from here on, whose program goes. Refuses while something else is done about it.
pub fn hold(app: &App, provider: &Provider) -> Result<()> {
    if is_under_way(app, &provider.id) {
        refuse!({ "providerId": provider.id }, "{} is already updating", provider.name);
    }
    app.providers.doing.lock().insert(provider.id.clone(), Doing::Held);
    Ok(())
}

pub fn let_start(app: &App, id: &str) {
    app.providers.doing.lock().remove(id);
}

/// Starts the update of an agent, unless that is under way.
pub async fn bring(app: &'static App, id: &str) -> Result<()> {
    if is_under_way(app, id) { Ok(()) } else { ask(app, id).await.map(drop) }
}

pub async fn updates(ctx: Ctx, Refresh { refresh }: Refresh) -> Result<Vec<AgentUpdate>> {
    if refresh {
        check::check(ctx.app).await?;
    }
    ctx.app.read(|view| rows(view, ctx.app))
}

pub async fn update(ctx: Ctx, ProviderParams { provider_id }: ProviderParams) -> Result<AgentUpdate> {
    ask(ctx.app, &provider_id).await
}

/// Starts what a person asked for, and answers with where that is.
async fn ask(app: &'static App, id: &str) -> Result<AgentUpdate> {
    policy::check(Rule::UpdatesAgents)?;
    // What a check finds would be written over what this begins.
    if app.providers.doing.lock().values().any(|doing| *doing == Doing::Checking) {
        let _ = look(app).await;
    }
    let provider = app.providers.get(id)?;
    let Some(route) = route(&provider) else {
        provider.is_on()?;
        refuse!({ "providerId": id }, "{id} has no update Boite can run on this machine")
    };
    if app.read(|view| known(view, id))?.checked_at.is_none() {
        look(app).await?;
    }
    if wait::is_hurried(app, id)? {
        return shown(app, id);
    }
    if is_under_way(app, id) {
        refuse!({ "providerId": id }, "{} is already updating", provider.name);
    }
    let mut row = shown(app, id)?;
    // The program may have reached the last release since, by hand or by its own updater.
    if row.state == UpdateState::Failed && route == Route::Own && check::calms(app, &provider).await? {
        row = shown(app, id)?;
        if row.latest.is_some() && !is_behind(&row) {
            return Ok(row);
        }
    }
    let AgentUpdate { current, latest, .. } = &row;
    // One that cannot say what its last release is finds out by itself.
    let is_blind = route == Route::Own && latest.is_none() && current.is_some();
    if !is_blind && !is_behind(&row) {
        refuse!(
            { "providerId": id, "current": current, "latest": latest },
            "{} is already on its newest known version", provider.name
        );
    }
    begin(app, &provider, false)?;
    shown(app, id)
}

fn begin(app: &'static App, provider: &Arc<Provider>, automatic: bool) -> Result<()> {
    policy::check(Rule::UpdatesAgents)?;
    match route(provider) {
        Some(Route::Managed) => ours::bring(app, provider),
        Some(Route::Own) => run::begin(app, provider, automatic),
        None => Err(Error::Refused(format!("{} has no update Boite can run on this machine", provider.id))),
    }
}

pub fn skip(tx: &mut Tx, SkipParams { provider_id, version }: SkipParams) -> Result<AgentUpdate> {
    let provider = tx.app.providers.get(&provider_id)?;
    if route(&provider).is_none() {
        return Err(Error::missing("provider update", &provider_id));
    }
    let known = note(tx, &provider_id, |known| known.skipped = version)?;
    // One that waits may be for the very version nobody wants now.
    tx.then(|app| app.providers.ended.notify_waiters());
    Ok(row(tx.app, &provider, &known))
}

/// The versions that nobody wanted in the Boite before this one.
pub fn take_over(tx: &mut Tx, skipped: BTreeMap<String, String>) -> Result<()> {
    skipped.into_iter().try_for_each(|(id, version)| remember(tx, &id, |known| known.skipped = Some(version)).map(drop))
}

/// The installation that a person asked for by hand has ended well.
pub fn landed(app: &'static App, id: &str) -> Result<()> {
    app.write(|tx| {
        let now = tx.now;
        note(tx, id, |known| (known.failed, known.checked_at) = (None, Some(now))).map(drop)
    })
}

/// `None` for an agent there is nothing to update of.
fn route(provider: &Provider) -> Option<Route> {
    provider.installed().ok()?;
    if provider.managed().is_some() {
        provider.profile.install.as_ref().map(|_| Route::Managed)
    } else {
        (!provider.profile.update.args.is_empty()).then_some(Route::Own)
    }
}

/// Whether updates start by themselves is another choice now: one that waits may not be wanted any more.
pub fn chosen(tx: &mut Tx) {
    tx.then(|app| app.providers.ended.notify_waiters());
}

fn known(db: &Db, id: &str) -> Result<Known> {
    Ok(db.document::<BTreeMap<String, Known>>(KNOWN)?.remove(id).unwrap_or_default())
}

/// Changes what is known of an agent, and tells the clients.
fn note(tx: &mut Tx, id: &str, change: impl FnOnce(&mut Known)) -> Result<Known> {
    let known = remember(tx, id, change)?;
    tx.emit(&UpdatesChanged(rows(tx, tx.app)?));
    Ok(known)
}

fn remember(tx: &mut Tx, id: &str, change: impl FnOnce(&mut Known)) -> Result<Known> {
    let mut all: BTreeMap<String, Known> = tx.document(KNOWN)?;
    let known = all.entry(id.into()).or_default();
    change(known);
    let known = known.clone();
    tx.put_document(KNOWN, &all)?;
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
    let none = Known::default();
    let mut all = app.providers.all();
    // The program of one that is being replaced may be gone for a moment.
    all.retain(|provider| route(provider).is_some() || is_held(app, &provider.id));
    order::by_key(&mut all, |provider| provider.name.to_lowercase());
    Ok(all.iter().map(|provider| row(app, provider, known.get(&provider.id).unwrap_or(&none))).collect())
}

fn shown(app: &'static App, id: &str) -> Result<AgentUpdate> {
    let provider = app.providers.get(id)?;
    app.read(|view| Ok(row(app, &provider, &known(view, id)?)))
}

fn row(app: &App, provider: &Provider, known: &Known) -> AgentUpdate {
    let route = route(provider).unwrap_or(Route::Own);
    let (state, waiting) = match app.providers.doing.lock().get(&provider.id) {
        Some(Doing::Checking) => (UpdateState::Checking, None),
        Some(Doing::Waiting { threads, .. }) => (UpdateState::Updating, Some(threads.clone())),
        Some(Doing::Bringing | Doing::Held) => (UpdateState::Updating, Some(vec![])),
        None if known.failed.is_some() => (UpdateState::Failed, None),
        None => (UpdateState::Idle, None),
    };
    let current = provider.version().map(String::from);
    let latest = match installs::offer(app, provider).filter(|_| route == Route::Managed) {
        Some(offer) if current.as_ref().is_some_and(|has| installs::is_current(has, &offer)) => current.clone(),
        Some(offer) => Some(offer.version),
        None => known.latest.clone(),
    };
    let (failed_phase, message) = known.failed.clone().filter(|_| state == UpdateState::Failed).unzip();
    let mut row = AgentUpdate {
        provider_id: provider.id.clone(),
        name: provider.name.clone(),
        route,
        current,
        latest,
        pending: false,
        skipped: known.skipped.clone(),
        state,
        message,
        failed_phase,
        checked_at: known.checked_at,
        waiting_for: waiting.as_ref().map(Vec::len),
        waiting_thread_ids: waiting,
    };
    let rests = matches!(state, UpdateState::Idle | UpdateState::Failed);
    row.pending = rests && is_behind(&row) && row.skipped != row.latest;
    row
}

/// Whether there is another release to have. Of its own, Boite offers whatever it knows, newer or not.
fn is_behind(row: &AgentUpdate) -> bool {
    let (Some(has), Some(last)) = (&row.current, &row.latest) else { return false };
    if row.route == Route::Managed { has != last } else { newest::is_newer(has, last) }
}
