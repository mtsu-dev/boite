//! Finding out what is new of every agent, and when.

use super::{Doing, begin, is_under_way, note, read, remember, route, rows, run, tell};
use crate::{
    App,
    error::{Result, log},
    policy,
    providers::{Provider, settle},
    settings::settings,
    store::Tx,
    timers::{self, Timer},
    turns,
};
use api::{
    Time,
    installs::{AgentUpdate, Phase, Route, UpdateState},
    policy::Rule,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{sync::Semaphore, task::JoinSet};

/// How long after the start, and before a new try when it was no good moment.
pub const SOON: Duration = Duration::from_secs(10 * 60);
const EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// How many agents are asked at once: an old machine cannot start all of them together.
const AT_ONCE: usize = 2;

/// Goes on with what the last core left waiting, and checks from now on.
pub fn start(app: &'static App) -> Result<()> {
    run::resume(app);
    app.write(|tx| {
        let first = first(tx)?;
        timers::set(tx, &Timer::Updates, first)?;
        // An update that the last core did not see the end of held them.
        for provider in tx.app.providers.all() {
            if !is_under_way(tx.app, &provider.id) {
                turns::unpause(tx, &provider.id, turns::Update::Dropped)?;
            }
        }
        turns::begin_waiting(tx)
    })
}

/// The first check, which leaves the start in peace: six hours after the last one, or soon when there is something that
/// one could not know.
fn first(tx: &Tx) -> Result<Time> {
    let (rows, automatic) = (rows(tx, tx.app)?, settings(tx)?.auto_update_harnesses);
    let is_unknown = |row: &AgentUpdate| match row.checked_at {
        None => automatic,
        Some(_) => row.route == Route::Own && row.current.is_none() || automatic && row.pending,
    };
    let last = rows.iter().filter_map(|row| row.checked_at).min().filter(|_| !rows.iter().any(is_unknown));
    let soon = tx.now + SOON;
    Ok(last.map_or(soon, |last| (last + EVERY).clamp(soon, tx.now + EVERY)))
}

/// It is time to check.
pub fn due(tx: &mut Tx) -> Result<()> {
    let is_off = policy::forbids(Rule::UpdatesAgents);
    let automatic = settings(tx)?.auto_update_harnesses;
    let last = rows(tx, tx.app)?.iter().map(|row| row.checked_at).min().flatten();
    let is_recent = last.is_some_and(|last| tx.now < last + (EVERY - SOON));
    // Who only wants to hear of them can wait until nobody works. Updates themselves wait for the agents anyway.
    let schedule = turns::schedule(tx)?;
    let waits = !is_off && !is_recent && !automatic && !(schedule.running.is_empty() && schedule.queued.is_empty());
    timers::set(tx, &Timer::Updates, tx.now + if waits { SOON } else { EVERY })?;
    if !is_off && !waits {
        tx.then(move |app| {
            host::task::spawn(async move {
                let done = async {
                    if !is_recent {
                        look(app).await?;
                    }
                    if automatic { bring_all(app) } else { Ok(()) }
                };
                if let Err(error) = done.await {
                    log!("checking agent updates: {}", error.problem().message);
                }
            });
        });
    }
    Ok(())
}

fn bring_all(app: &'static App) -> Result<()> {
    for row in app.read(|view| rows(view, app))?.iter().filter(|row| row.pending && row.state == UpdateState::Idle) {
        if let Err(error) = begin(app, &app.providers.get(&row.provider_id)?, true) {
            log!("automatic update of {}: {}", row.provider_id, error.problem().message);
        }
    }
    Ok(())
}

/// The same check, for a person who asks for it.
pub async fn check(app: &'static App) -> Result<()> {
    if policy::forbids(Rule::UpdatesAgents) {
        return Err(policy::read().refusal_of("the version check", Rule::UpdatesAgents));
    }
    look(app).await
}

/// Reads every agent, once for all who ask meanwhile.
pub async fn look(app: &'static App) -> Result<()> {
    // It goes on when whoever asked first is gone.
    app.providers.checks.get((), async { host::task::spawn(read_all(app)).await? }).await
}

async fn read_all(app: &'static App) -> Result<()> {
    // Two agents can share a name, and only the version tells which one is here.
    let since = Instant::now();
    settle(app).await;
    let mut asked = app.providers.all();
    asked.retain(|provider| {
        let mut doing = app.providers.doing.lock();
        let is_free = route(provider).is_some() && !doing.contains_key(&provider.id);
        is_free && doing.insert(provider.id.clone(), Doing::Checking).is_none()
    });
    tell(app)?;
    let room = Arc::new(Semaphore::new(AT_ONCE));
    let read: JoinSet<_> = asked
        .into_iter()
        .map(|provider| {
            let room = room.clone();
            async move {
                let _alone = room.acquire().await;
                let latest = read(app, &provider, since).await;
                keep(app, &provider, latest)
            }
        })
        .collect();
    read.join_all().await.into_iter().collect::<Result<()>>()?;
    tell(app)
}

fn keep(app: &'static App, provider: &Provider, latest: Result<Option<String>>) -> Result<()> {
    app.providers.doing.lock().remove(&provider.id);
    app.write(|tx| {
        let now = tx.now;
        remember(tx, &provider.id, |known| {
            known.checked_at = Some(now);
            match latest {
                Ok(latest) => (known.latest, known.failed) = (latest, None),
                Err(error) => known.failed = Some((Phase::Check, run::said(error))),
            }
        })
        .map(drop)
    })
}

/// The version of an agent, which its program keeps, and then its last one.
async fn read(app: &'static App, provider: &Provider, since: Instant) -> Result<Option<String>> {
    if route(provider) == Some(Route::Own) {
        read::version(app, &provider.id).await?;
    }
    read::latest(app, &*app.providers.get(&provider.id)?, since).await
}

/// Reads an agent again whose update failed. `false` when it does not answer, so what is known stays.
pub async fn calms(app: &'static App, provider: &Provider) -> Result<bool> {
    let Ok(latest) = read(app, provider, Instant::now()).await else { return Ok(false) };
    app.write(|tx| {
        let now = tx.now;
        note(tx, &provider.id, |known| {
            (known.latest, known.failed, known.checked_at) = (latest, None, Some(now));
        })
    })?;
    Ok(true)
}
