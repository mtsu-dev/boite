//! Taking releases away: those that a newer one replaced, and what an agent has once nobody wants it here.

use super::{Shelf, is_at_work, offer, shelf, state};
use crate::{
    App,
    error::{Result, log, refuse},
    providers::{Provider, file::Install, reload, updates},
    router::Ctx,
    store::Tx,
    turns,
};
use api::installs::{InstallState, Progress, ProviderParams};
use host::task::spawn_blocking;
use std::{fs, path::Path, pin::pin, sync::Arc, time::Duration};
use tokio::time::{Instant, timeout_at};

/// How long the processes of an agent that has nothing to do have to end.
const ENDING: Duration = Duration::from_secs(5);

/// Ends the changes of releases that the last core did not live to end, before anything reads which are in use.
pub fn settle(dir: &Path) {
    for agent in fs::read_dir(dir.join("agents")).into_iter().flatten().flatten() {
        if let Err(error) = Shelf::at(agent.path()).settle() {
            log!("{}: an update that did not finish could not be settled: {error}", agent.path().display());
        }
    }
}

/// Deletes what the last core left: releases that were replaced, and downloads of those that nobody offers any more.
pub fn tidy(app: &'static App) {
    spawn_blocking(move || {
        for provider in app.providers.all() {
            if let Err(error) = clear(app, &provider.id) {
                log!("the releases of {}: {error:?}", provider.id);
            }
            // One that follows its publisher may have stopped halfway to a release that nobody asked about yet.
            let pinned = provider.profile.install.as_ref().filter(|install| install.latest.is_none());
            if let Some(pinned) = pinned.filter(|_| !is_at_work(app, &provider.id)) {
                Shelf::new(&app.dir, &provider.id).clear_downloads(Some(&pinned.version));
            }
        }
    });
}

/// Deletes the releases of an agent that nothing uses, now and once the last program of an older one has ended.
pub fn clear(app: &'static App, id: &str) -> Result<()> {
    if !sweep(app, id)? {
        let id = id.to_string();
        host::task::spawn(async move {
            loop {
                // Before looking, so that what ends right after is heard.
                let mut ended = pin!(app.providers.ended.notified());
                ended.as_mut().enable();
                match sweep(app, &id) {
                    Ok(false) => ended.await,
                    Ok(true) => return,
                    Err(error) => return log!("the releases of {id}: {error:?}"),
                }
            }
        });
    }
    Ok(())
}

fn sweep(app: &'static App, id: &str) -> Result<bool> {
    let at_work = app.read(|view| turns::programs(view))?;
    Ok(Shelf::new(&app.dir, id).clear(&at_work))
}

pub async fn uninstall(ctx: Ctx, ProviderParams { provider_id: id }: ProviderParams) -> Result<InstallState> {
    let app = ctx.app;
    let provider = app.providers.get(&id)?;
    let Some(install) = offer(app, &provider) else {
        refuse!({ "providerId": id }, "{id} has nothing Boite installed")
    };
    if is_at_work(app, &id) {
        refuse!({ "providerId": id }, "an install of {id} is running");
    }
    app.write(|tx| {
        // Nothing of it starts from here on. What is at work is not cut for this.
        if turns::working(tx, &id)?.is_empty() {
            updates::hold(app, &provider)
        } else {
            refuse_busy(&id, running(tx, &provider)?)
        }
    })?;
    let gone = remove_all(app, &provider, install).await;
    updates::let_start(app, &id);
    app.write(turns::begin_waiting)?;
    updates::tell(app)?;
    gone
}

async fn remove_all(app: &'static App, provider: &Arc<Provider>, install: Install) -> Result<InstallState> {
    let left = still(app, provider).await?;
    if left > 0 {
        refuse_busy(&provider.id, left)?;
    }
    let (shelf, provider) = (Shelf::new(&app.dir, &provider.id), provider.clone());
    spawn_blocking(move || {
        app.providers.attempts.lock().remove(&provider.id);
        // The link goes first: what it leads to is not in use from here on, however far the rest gets.
        shelf::remove(&shelf.current())?;
        shelf::remove(shelf.home())?;
        reload(app)?;
        let absent = InstallState::Absent { version: install.version, archive_bytes: install.archive_bytes };
        let state = state(app, &*app.providers.get(&provider.id)?).unwrap_or(absent);
        app.hub.lock().emit(&Progress { provider_id: provider.id.clone(), state: state.clone() });
        Ok(state)
    })
    .await?
}

fn refuse_busy(id: &str, left: usize) -> Result<()> {
    let processes = if left == 1 { "process" } else { "processes" };
    refuse!({ "providerId": id, "leases": left }, "{id} is running {left} {processes} right now")
}

/// How many processes run from the releases of an agent.
fn running(tx: &Tx, provider: &Provider) -> Result<usize> {
    let shelf = Shelf::new(&tx.app.dir, &provider.id);
    Ok(turns::programs(tx)?.iter().filter(|program| Path::new(program).starts_with(shelf.home())).count())
}

/// The same, once those with nothing to do had the time to end.
async fn still(app: &'static App, provider: &Provider) -> Result<usize> {
    let until = Instant::now() + ENDING;
    loop {
        let mut ended = pin!(app.providers.ended.notified());
        ended.as_mut().enable();
        let left = app.write(|tx| {
            turns::let_go(tx, "providerId", &provider.id)?;
            running(tx, provider)
        })?;
        if left == 0 || timeout_at(until, ended).await.is_err() {
            return Ok(left);
        }
    }
}
